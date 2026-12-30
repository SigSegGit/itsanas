//! A small text file of the account's paths beside the store, one a line: what
//! a person asked of this machine alone ([`crate::always`], [`crate::made`]).
//! Read while a round holds the database, which is why it is not in it.

use std::collections::BTreeSet;
use std::path::Path;

/// Every path of the record named `record`, none when it cannot be read.
pub(crate) fn list(dir: &Path, record: &str) -> BTreeSet<String> {
    let text = std::fs::read(dir.join(record)).unwrap_or_default();
    String::from_utf8_lossy(&text)
        .lines()
        .filter(|line| !line.is_empty())
        .map(str::to_owned)
        .collect()
}

pub(crate) fn save(dir: &Path, record: &str, paths: &BTreeSet<String>) -> std::io::Result<()> {
    let mut text = String::new();
    for path in paths {
        text.push_str(path);
        text.push('\n');
    }
    crate::whole::replace(dir, record, &text)
}

/// A file or a folder has another name: it, and what is below it, is in the
/// record by the new one.
pub(crate) fn renamed(dir: &Path, record: &str, from: &str, to: &str) -> std::io::Result<()> {
    let _turn = crate::trash::edit();
    let paths = list(dir, record);
    let (from, to) = (from.trim_matches('/'), to.trim_matches('/'));
    let next: BTreeSet<String> = paths
        .iter()
        .map(|kept| match kept.strip_prefix(from) {
            Some(rest) if rest.is_empty() || rest.starts_with('/') => format!("{to}{rest}"),
            _ => kept.clone(),
        })
        .collect();
    if next == paths {
        return Ok(());
    }
    save(dir, record, &next)
}
