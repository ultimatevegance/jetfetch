//! Dates use the local civil calendar, including short and long days at DST boundaries.
use crate::{
    i18n::t,
    model::{Download, Status},
};
use anyhow::{Context, Result, ensure};
use jiff::{Timestamp, Zoned, tz::TimeZone};
use std::{
    collections::HashMap,
    io::{BufWriter, Write},
    path::Path,
};
use uuid::Uuid;

pub fn display_time(unix: u64) -> String {
    let Ok(timestamp) = i64::try_from(unix)
        .map_err(|_| ())
        .and_then(|s| Timestamp::from_second(s).map_err(|_| ()))
    else {
        return "—".into();
    };
    timestamp
        .to_zoned(TimeZone::system())
        .strftime("%Y-%m-%d %H:%M")
        .to_string()
}

pub fn since(days: u8) -> u64 {
    if days == 0 {
        return 0;
    }
    Zoned::now()
        .checked_sub(jiff::Span::new().days(days as i64 - 1))
        .and_then(|time| time.start_of_day())
        .ok()
        .map(|time| time.timestamp().as_second().max(0) as u64)
        .unwrap_or_default()
}

fn cell(s: &str) -> String {
    // Treat untrusted filenames as text in spreadsheet readers.
    let prefix = if s.trim_start().starts_with(['=', '+', '-', '@']) {
        "'"
    } else {
        ""
    };
    format!("\"{prefix}{}\"", s.replace('"', "\"\""))
}

pub fn export(tasks: &[Download], ids: &[Uuid], path: &Path) -> Result<()> {
    ensure!(
        path.extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("csv")),
        t("history_export_error")
    );
    let mut temp = tempfile::NamedTempFile::new_in(path.parent().context(t("bad_path"))?)?;
    let by_id = tasks
        .iter()
        .filter(|task| matches!(task.status, Status::Complete | Status::Failed))
        .map(|task| (task.id, task))
        .collect::<HashMap<_, _>>();
    let mut out = BufWriter::new(temp.as_file_mut());
    out.write_all(b"\xef\xbb\xbf")?;
    let fields = [
        "filename",
        "source",
        "status",
        "history_bytes",
        "history_created",
        "history_finished",
    ];
    write!(out, "{}\r\n", fields.map(|field| cell(t(field))).join(","))?;
    for id in ids {
        let Some(task) = by_id.get(id) else {
            continue;
        };
        let row = [
            cell(&task.name),
            cell(&task.host()),
            cell(task.status.label()),
            task.done.to_string(),
            cell(&display_time(task.created)),
            cell(&task.finished.map(display_time).unwrap_or_default()),
        ];
        write!(out, "{}\r\n", row.join(","))?;
    }
    out.flush()?;
    drop(out);
    temp.as_file().sync_all()?;
    crate::publication::commit_temp(temp, path)?;
    Ok(())
}
