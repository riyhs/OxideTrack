use anyhow::Result;
use std::path::Path;

use crate::app::{fmt_cost, fmt_tokens};
use crate::config::Config;
use crate::db::{Database, ModelRow, ProjectRow, ProviderRow, UsageSummary};

pub struct Report {
    pub generated_at: String,
    pub days: i64,
    pub summary: UsageSummary,
    pub models: Vec<ModelRow>,
    pub providers: Vec<ProviderRow>,
    pub projects: Vec<ProjectRow>,
    pub daily_labels: Vec<String>,
    pub daily_tokens: Vec<i64>,
    pub daily_costs: Vec<f64>,
}

pub fn build_report(db: &Database, cfg: &Config, days: i64) -> Result<Report> {
    let daily = db.daily_usage(days, cfg.timezone_offset_hours)?;
    let mut models = db.by_model(days)?;
    // Populate input_cost_usd / output_cost_usd using current pricing (same
    // logic as App::reload so HTML export shows correct per-direction costs).
    for m in &mut models {
        let [in_p, out_p] = cfg.model_pricing(&m.model);
        m.input_cost_usd = (m.input_tokens as f64 / 1_000_000.0) * in_p;
        m.output_cost_usd = (m.output_tokens as f64 / 1_000_000.0) * out_p;
    }
    Ok(Report {
        generated_at: chrono::Utc::now().format("%Y-%m-%d %H:%M UTC").to_string(),
        days,
        summary: db.summary(days)?,
        models,
        providers: db.by_provider(days)?,
        projects: db.by_project(days)?,
        daily_labels: daily.iter().map(|d| d.date[5..].to_string()).collect(), // MM-DD
        daily_tokens: daily.iter().map(|d| d.total_tokens).collect(),
        daily_costs: daily.iter().map(|d| d.cost_usd).collect(),
    })
}

pub fn write_html(r: &Report, output: &Path) -> Result<()> {
    // Ensure parent directory exists
    if let Some(parent) = output.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let html = render_html(r);
    std::fs::write(output, html)?;
    Ok(())
}

/// Write raw usage records as a CSV file.
///
/// Columns: `recorded_at,source,provider,model,project,input_tokens,output_tokens,
///           cache_read_tokens,cache_write_tokens,cost_usd,input_cost_usd,output_cost_usd,
///           source_session_id`
pub fn write_csv(db: &Database, cfg: &Config, days: i64, output: &Path) -> Result<()> {
    if let Some(parent) = output.parent() {
        std::fs::create_dir_all(parent)?;
    }

    let records = db.raw_for_csv(days)?;

    let mut csv = String::from(
        "recorded_at,source,provider,model,project,input_tokens,output_tokens,\
         cache_read_tokens,cache_write_tokens,cost_usd,input_cost_usd,output_cost_usd,\
         source_session_id\n",
    );

    for r in &records {
        let [in_p, out_p] = cfg.model_pricing(&r.model);
        let input_cost = (r.input_tokens as f64 / 1_000_000.0) * in_p;
        let output_cost = (r.output_tokens as f64 / 1_000_000.0) * out_p;

        csv.push_str(&csv_field(&r.recorded_at));
        csv.push(',');
        csv.push_str(&csv_field(&r.source));
        csv.push(',');
        csv.push_str(&csv_field(&r.provider));
        csv.push(',');
        csv.push_str(&csv_field(&r.model));
        csv.push(',');
        csv.push_str(&csv_field(r.project.as_deref().unwrap_or("")));
        csv.push(',');
        csv.push_str(&r.input_tokens.to_string());
        csv.push(',');
        csv.push_str(&r.output_tokens.to_string());
        csv.push(',');
        csv.push_str(&r.cache_read_tokens.to_string());
        csv.push(',');
        csv.push_str(&r.cache_write_tokens.to_string());
        csv.push(',');
        csv.push_str(&format!("{:.8}", r.cost_usd));
        csv.push(',');
        csv.push_str(&format!("{:.8}", input_cost));
        csv.push(',');
        csv.push_str(&format!("{:.8}", output_cost));
        csv.push(',');
        csv.push_str(&csv_field(r.source_session_id.as_deref().unwrap_or("")));
        csv.push('\n');
    }

    std::fs::write(output, csv)?;
    Ok(())
}

/// Quote a CSV field value if it contains commas, quotes, or newlines.
fn csv_field(s: &str) -> String {
    if s.contains(',') || s.contains('"') || s.contains('\n') || s.contains('\r') {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_string()
    }
}

fn render_html(r: &Report) -> String {
    let model_rows = r
        .models
        .iter()
        .map(|m| {
            format!(
                "<tr><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>",
                esc(&m.model),
                esc(&m.provider),
                fmt_tokens(m.total_tokens),
                fmt_tokens(m.input_tokens),
                fmt_tokens(m.output_tokens),
                fmt_cost(m.input_cost_usd),
                fmt_cost(m.output_cost_usd),
                fmt_cost(m.cost_usd),
            )
        })
        .collect::<Vec<_>>()
        .join("\n");

    let provider_rows = r
        .providers
        .iter()
        .map(|p| {
            format!(
                "<tr><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>",
                esc(&p.provider),
                fmt_tokens(p.total_tokens),
                fmt_cost(p.cost_usd),
                p.request_count,
            )
        })
        .collect::<Vec<_>>()
        .join("\n");

    let project_rows = r
        .projects
        .iter()
        .map(|p| {
            format!(
                "<tr><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>",
                esc(&p.project),
                fmt_tokens(p.total_tokens),
                fmt_cost(p.cost_usd),
                p.request_count,
            )
        })
        .collect::<Vec<_>>()
        .join("\n");

    // Chart.js data
    let labels_js = r
        .daily_labels
        .iter()
        .map(|l| format!("\"{}\"", esc_js(l)))
        .collect::<Vec<_>>()
        .join(",");
    let tokens_js = r
        .daily_tokens
        .iter()
        .map(|t| t.to_string())
        .collect::<Vec<_>>()
        .join(",");
    let costs_js = r
        .daily_costs
        .iter()
        .map(|c| format!("{:.6}", c))
        .collect::<Vec<_>>()
        .join(",");

    format!(
        r#"<!DOCTYPE html>
<html lang="en">
<head>
  <meta charset="UTF-8">
  <meta name="viewport" content="width=device-width, initial-scale=1">
  <title>Token Usage Report — {generated_at}</title>
  <script src="https://cdn.jsdelivr.net/npm/chart.js@4.4.8/dist/chart.umd.min.js"></script>
  <style>
    :root {{
      --bg: #0f1117; --card: #1a1d27; --border: #2a2d3a;
      --text: #e2e8f0; --dim: #64748b; --accent: #38bdf8;
      --green: #4ade80; --yellow: #facc15;
    }}
    * {{ box-sizing: border-box; margin: 0; padding: 0; }}
    body {{ background: var(--bg); color: var(--text); font-family: 'Segoe UI', system-ui, sans-serif; padding: 2rem; }}
    h1 {{ color: var(--accent); font-size: 1.5rem; margin-bottom: 0.25rem; }}
    .meta {{ color: var(--dim); font-size: 0.85rem; margin-bottom: 2rem; }}
    .cards {{ display: grid; grid-template-columns: repeat(auto-fit, minmax(160px, 1fr)); gap: 1rem; margin-bottom: 2rem; }}
    .card {{ background: var(--card); border: 1px solid var(--border); border-radius: 8px; padding: 1rem; }}
    .card .label {{ color: var(--dim); font-size: 0.75rem; text-transform: uppercase; letter-spacing: .05em; }}
    .card .value {{ color: var(--green); font-size: 1.6rem; font-weight: 700; margin: 0.25rem 0; }}
    .card .sub {{ color: var(--yellow); font-size: 0.85rem; }}
    .section {{ background: var(--card); border: 1px solid var(--border); border-radius: 8px; padding: 1.25rem; margin-bottom: 1.5rem; }}
    .section h2 {{ color: var(--accent); font-size: 1rem; margin-bottom: 1rem; }}
    table {{ width: 100%; border-collapse: collapse; font-size: 0.875rem; }}
    th {{ color: var(--dim); text-align: left; padding: 0.5rem 0.75rem; border-bottom: 1px solid var(--border); font-weight: 600; }}
    td {{ padding: 0.5rem 0.75rem; border-bottom: 1px solid #1e2130; }}
    tr:last-child td {{ border-bottom: none; }}
    tr:hover td {{ background: #1e2130; }}
    .chart-wrap {{ height: 240px; }}
  </style>
</head>
<body>
  <h1>🤖 Token Usage Report</h1>
  <p class="meta">Generated: {generated_at} &nbsp;·&nbsp; Period: last {days} days</p>

  <div class="cards">
    <div class="card">
      <div class="label">Total Tokens</div>
      <div class="value">{total_tokens}</div>
      <div class="sub">↑ {in_tokens} in &nbsp; ↓ {out_tokens} out</div>
    </div>
    <div class="card">
      <div class="label">Total Cost</div>
      <div class="value" style="color:var(--yellow)">{total_cost}</div>
      <div class="sub">{req_count} requests</div>
    </div>
  </div>

  <div class="section">
    <h2>Daily Token Usage</h2>
    <div class="chart-wrap">
      <canvas id="tokenChart"></canvas>
    </div>
  </div>

  <div class="section">
    <h2>Daily Cost</h2>
    <div class="chart-wrap">
      <canvas id="costChart"></canvas>
    </div>
  </div>

  <div class="section">
    <h2>By Model</h2>
    <table>
      <thead><tr><th>Model</th><th>Provider</th><th>Total</th><th>Input</th><th>Output</th><th>In $</th><th>Out $</th><th>Cost</th></tr></thead>
      <tbody>{model_rows}</tbody>
    </table>
  </div>

  <div class="section">
    <h2>By Provider</h2>
    <table>
      <thead><tr><th>Provider</th><th>Total Tokens</th><th>Cost</th><th>Requests</th></tr></thead>
      <tbody>{provider_rows}</tbody>
    </table>
  </div>

  <div class="section">
    <h2>By Project</h2>
    <table>
      <thead><tr><th>Project</th><th>Total Tokens</th><th>Cost</th><th>Requests</th></tr></thead>
      <tbody>{project_rows}</tbody>
    </table>
  </div>

  <script>
    new Chart(document.getElementById('tokenChart'), {{
      type: 'bar',
      data: {{
        labels: [{labels_js}],
        datasets: [{{
          label: 'Tokens',
          data: [{tokens_js}],
          backgroundColor: 'rgba(56,189,248,0.6)',
          borderColor: 'rgba(56,189,248,1)',
          borderWidth: 1,
          borderRadius: 3,
        }}]
      }},
      options: {{
        responsive: true,
        maintainAspectRatio: false,
        plugins: {{ legend: {{ display: false }} }},
        scales: {{
          x: {{ ticks: {{ color: '#64748b' }}, grid: {{ color: '#1e2130' }} }},
          y: {{ ticks: {{ color: '#64748b' }}, grid: {{ color: '#1e2130' }} }},
        }}
      }}
    }});
    new Chart(document.getElementById('costChart'), {{
      type: 'bar',
      data: {{
        labels: [{labels_js}],
        datasets: [{{
          label: 'Cost (USD)',
          data: [{costs_js}],
          backgroundColor: 'rgba(250,204,21,0.6)',
          borderColor: 'rgba(250,204,21,1)',
          borderWidth: 1,
          borderRadius: 3,
        }}]
      }},
      options: {{
        responsive: true,
        maintainAspectRatio: false,
        plugins: {{ legend: {{ display: false }} }},
        scales: {{
          x: {{ ticks: {{ color: '#64748b' }}, grid: {{ color: '#1e2130' }} }},
          y: {{ ticks: {{ color: '#64748b', callback: (v) => '$' + v.toFixed(4) }}, grid: {{ color: '#1e2130' }} }},
        }}
      }}
    }});
  </script>
</body>
</html>"#,
        generated_at = r.generated_at,
        days = r.days,
        total_tokens = fmt_tokens(r.summary.total_tokens),
        in_tokens = fmt_tokens(r.summary.input_tokens),
        out_tokens = fmt_tokens(r.summary.output_tokens),
        total_cost = fmt_cost(r.summary.cost_usd),
        req_count = r.summary.request_count,
        model_rows = model_rows,
        provider_rows = provider_rows,
        project_rows = project_rows,
        labels_js = labels_js,
        tokens_js = tokens_js,
        costs_js = costs_js,
    )
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

/// Escape a string for safe embedding in a JavaScript string literal.
fn esc_js(s: &str) -> String {
    s.replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\'', "\\'")
        .replace('\n', "\\n")
        .replace('\r', "\\r")
        .replace('<', "\\u003c")
        .replace('>', "\\u003e")
}
