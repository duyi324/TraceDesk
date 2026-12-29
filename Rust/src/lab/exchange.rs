use super::*;
use anyhow::{anyhow, bail};
use calamine::{Reader, open_workbook_auto};
use std::{
    ffi::OsString,
    fs::{self, File},
    io::{BufWriter, Read, Write},
    path::Path,
};

fn checked_file(path: &Path, limit: u64) -> Result<File> {
    let f = File::open(path)?;
    ensure!(f.metadata()?.len() <= limit, "文件超出 {} MiB", limit >> 20);
    Ok(f)
}

pub fn load_suite(path: &Path) -> Result<Suite> {
    let mut s = String::new();
    checked_file(path, 8 << 20)?.read_to_string(&mut s)?;
    let suite: Suite = serde_json::from_str(s.trim_start_matches('\u{feff}'))?;
    suite.validate()?;
    Ok(suite)
}
pub fn save_suite(path: &Path, suite: &Suite) -> Result<()> {
    suite.validate()?;
    fs::write(path, serde_json::to_vec_pretty(suite)?)?;
    Ok(())
}
fn ext(path: &Path) -> String {
    path.extension()
        .unwrap_or_default()
        .to_string_lossy()
        .to_ascii_lowercase()
}

fn decode_rows(rows: Vec<Vec<String>>) -> Result<Vec<Step>> {
    let mut steps = vec![];
    for (i, row) in rows.iter().enumerate() {
        if row.iter().all(|s| s.trim().is_empty()) {
            continue;
        }
        if i == 0
            && row
                .get(2)
                .is_some_and(|s| s.trim() == "发送" || s.trim().eq_ignore_ascii_case("send"))
        {
            continue;
        }
        let col = |i: usize| -> &str {
            let s = row.get(i).map_or("", String::as_str);
            s.strip_prefix('\'')
                .filter(|rest| needs_quote(rest))
                .unwrap_or(s)
        };
        let number = |column: usize, default: u64| -> Result<u64> {
            let s = col(column).trim();
            if s.is_empty() {
                return Ok(default);
            }
            s.parse::<u64>()
                .with_context(|| format!("第 {} 行第 {} 列须为整数", i + 1, column + 1))
        };
        ensure!(
            row.len() >= 3,
            "第 {} 行至少需要分组、名称、发送三列",
            i + 1
        );
        let step = Step {
            group: col(0).into(),
            name: col(1).into(),
            send: col(2).into(),
            expect: col(3).into(),
            timeout_ms: number(4, 500)?,
            retries: number(5, 0)?.try_into()?,
            wait_ms: number(6, 100)?,
            range: if col(7).is_empty() && col(8).is_empty() {
                None
            } else {
                Some([col(7).parse()?, col(8).parse()?])
            },
        };
        Check::compile(&step).with_context(|| format!("第 {} 行", i + 1))?;
        steps.push(step);
    }
    ensure!(
        (1..=MAX_STEPS).contains(&steps.len()),
        "表格须包含 1–512 条指令"
    );
    Ok(steps)
}

pub fn import_table(path: &Path) -> Result<Vec<Step>> {
    let file = checked_file(path, 4 << 20)?;
    let mut rows = vec![];
    match ext(path).as_str() {
        "csv" => {
            let mut csv = csv::ReaderBuilder::new()
                .has_headers(false)
                .flexible(true)
                .from_reader(file);
            for row in csv.records() {
                ensure!(rows.len() <= MAX_STEPS, "最多 512 条指令");
                rows.push(row?.iter().map(str::to_owned).collect());
            }
        }
        "xlsx" | "xls" => {
            let mut book = open_workbook_auto(path)?;
            let sheet = book
                .worksheet_range_at(0)
                .ok_or_else(|| anyhow!("工作簿中没有数据表"))??;
            ensure!(
                sheet.height() <= MAX_STEPS + 1 && sheet.width() <= 32,
                "工作表请控制在 513 行、32 列以内"
            );
            for row in sheet.rows() {
                rows.push(row.iter().map(ToString::to_string).collect());
            }
        }
        _ => bail!("支持 UTF-8 CSV、Excel .xlsx 和 .xls"),
    }
    decode_rows(rows)
}
fn needs_quote(s: &str) -> bool {
    s.trim_start().starts_with(['=', '+', '-', '@', '\'']) || s.starts_with(['\t', '\r', '\n'])
}
fn safe(s: &str) -> String {
    if needs_quote(s) {
        format!("'{s}")
    } else {
        s.to_owned()
    }
}
pub fn export_table(path: &Path, steps: &[Step]) -> Result<()> {
    let mut f = BufWriter::new(File::create(path)?);
    f.write_all(b"\xef\xbb\xbf")?;
    let mut out = csv::Writer::from_writer(f);
    out.write_record([
        "分组",
        "名称",
        "发送",
        "期望",
        "超时毫秒",
        "重试次数",
        "间隔毫秒",
        "最小值",
        "最大值",
    ])?;
    for s in steps {
        out.write_record([
            safe(&s.group),
            safe(&s.name),
            safe(&s.send),
            safe(&s.expect),
            s.timeout_ms.to_string(),
            s.retries.to_string(),
            s.wait_ms.to_string(),
            s.range.map(|r| r[0].to_string()).unwrap_or_default(),
            s.range.map(|r| r[1].to_string()).unwrap_or_default(),
        ])?;
    }
    out.flush()?;
    Ok(())
}
fn esc(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}
fn write_report(out: &mut impl Write, format: &str, r: &Report) -> Result<()> {
    match format {
        "json" => serde_json::to_writer_pretty(out, r)?,
        "csv" => {
            out.write_all(b"\xef\xbb\xbf")?;
            let mut w = csv::Writer::from_writer(out);
            w.write_record([
                "目标",
                "开始时间",
                "轮次",
                "序号",
                "指令",
                "结果",
                "尝试",
                "耗时ms",
                "发送HEX",
                "期望",
                "接收HEX",
                "说明",
            ])?;
            for t in &r.results {
                w.write_record([
                    safe(&r.target),
                    r.started.clone(),
                    t.round.to_string(),
                    t.step.to_string(),
                    safe(&t.name),
                    if t.passed { "通过" } else { "失败" }.to_owned(),
                    t.attempts.to_string(),
                    t.elapsed_ms.to_string(),
                    t.sent.clone(),
                    safe(&t.expected),
                    t.received.clone(),
                    safe(&t.note),
                ])?;
            }
            w.flush()?;
        }
        "html" => {
            writeln!(
                out,
                r#"<!doctype html><html lang="zh"><meta charset="utf-8"><title>TraceDesk · 测试报告</title><style>body{{font:14px system-ui;color:#172d49;margin:4%}}table{{border-collapse:collapse;width:100%}}td,th{{text-align:left;padding:10px;border-bottom:1px solid #d5dfea}}th{{background:#eaf0ff}}code{{overflow-wrap:anywhere}}.pass{{color:#007c70}}.fail{{color:#b22d39}}</style><h1>TraceDesk · {}</h1><p>{} · {}</p><p>计划 {}　通过 {}　失败 {}　未执行 {}</p><table><thead><tr><th>轮次 / 步骤</th><th>指令</th><th>结果</th><th>尝试</th><th>耗时</th><th>发送 / 期望 / 收到</th><th>说明</th></tr></thead><tbody>"#,
                if r.cancelled {
                    "测试取消"
                } else if r.success() {
                    "测试通过"
                } else {
                    "测试未通过"
                },
                esc(&r.target),
                esc(&r.started),
                r.planned,
                r.passed,
                r.failed,
                r.planned.saturating_sub(r.results.len())
            )?;
            for t in &r.results {
                writeln!(
                    out,
                    "<tr><td>{} / {}</td><td>{}</td><td class=\"{}\">{}</td><td>{}</td><td>{} ms</td><td><code>{}<br>{}<br>{}</code></td><td>{}</td></tr>",
                    t.round,
                    t.step,
                    esc(&t.name),
                    if t.passed { "pass" } else { "fail" },
                    if t.passed { "通过" } else { "失败" },
                    t.attempts,
                    t.elapsed_ms,
                    esc(&t.sent),
                    esc(&t.expected),
                    esc(&t.received),
                    esc(&t.note)
                )?;
            }
            writeln!(out, "</tbody></table></html>")?;
        }
        _ => bail!("报告请选择 json、csv 或 html 扩展名"),
    }
    Ok(())
}
pub fn save_report(path: &Path, report: &Report, overwrite: bool) -> Result<()> {
    let format = ext(path);
    ensure!(
        matches!(format.as_str(), "json" | "csv" | "html"),
        "无效报告格式"
    );
    let mut out = BufWriter::new(if overwrite {
        File::create(path)?
    } else {
        File::create_new(path)?
    });
    write_report(&mut out, &format, report)?;
    out.flush()?;
    Ok(())
}
pub fn run_cli(args: &[OsString]) -> i32 {
    let run = || -> Result<bool> {
        ensure!(
            args.len() == 2,
            "--run-suite <suite.json> <report.json|csv|html>"
        );
        let suite = load_suite(Path::new(&args[0]))?;
        let report = run_offline(&suite)?;
        save_report(Path::new(&args[1]), &report, false)?;
        Ok(report.success())
    };
    match run() {
        Ok(true) => 0,
        Ok(false) => 1,
        Err(e) => {
            eprintln!("{e:#}");
            2
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bundled_spreadsheet_and_csv_run_identically() {
        let p = Path::new("examples/Lab");
        let mut s = load_suite(&p.join("Temperature.suite.json")).unwrap();
        for file in ["Commands.csv", "Commands.xlsx"] {
            s.steps = import_table(&p.join(file)).unwrap();
            let r = run_offline(&s).unwrap();
            assert_eq!(r.passed, 6);
            assert!(r.success());
        }
        let s = load_suite(&p.join("Timeout.suite.json")).unwrap();
        let r = run_offline(&s).unwrap();
        assert!(!r.success() && r.results[0].attempts == 3);
    }
    #[test]
    fn table_roundtrip_and_report_escaping() {
        let path = std::env::temp_dir().join(format!("tdlab-{}-table.csv", std::process::id()));
        let mut s = Suite::default();
        s.steps[0].name = "=1+1, <script>".into();
        export_table(&path, &s.steps).unwrap();
        let rows = import_table(&path).unwrap();
        std::fs::remove_file(&path).unwrap();
        assert_eq!(rows[0].name, s.steps[0].name);
        assert_eq!(rows[0].range, Some([22., 28.]));
        assert_eq!(rows[1].expect, s.steps[1].expect);
        let mut text = vec![];
        write_report(&mut text, "html", &run_offline(&s).unwrap()).unwrap();
        let text = String::from_utf8(text).unwrap();
        assert!(text.contains("&lt;script&gt;") && !text.contains("<script>"));
    }
}
