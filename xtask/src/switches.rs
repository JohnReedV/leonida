//! Every switch a profile in gpu-profiles.json sets has a reader: its name as a
//! literal (`"LEONIDA_..."`) in Rust code under crates/ or apps/ that is not a
//! test. Every reader takes the whole name that way (`std::env::var`, `toggled!`,
//! `crate::ab::pick`, `live_flag`, the shader crate's `build.rs` scan). A switch
//! nothing reads still shows in `leonida config --graphics` and in testers'
//! reports as if it had been measured to do something.

use std::path::Path;

use anyhow::{Context, Result, bail};

const CATALOG: &str = "gpu-profiles.json";
const SOURCE_DIRS: &[&str] = &["crates", "apps"];

/// Files that name switches without reading them, with the reason.
const NOT_READERS: &[(&str, &str)] = &[
    (
        "crates/leonida-core/src/graphics.rs",
        "resolves the profiles and the [graphics] keys into switches",
    ),
    (
        "crates/leonida-core/src/switches.rs",
        "lists switches for the menu and the launcher; the code that uses one passes its name",
    ),
];

pub fn run(root: &Path) -> Result<()> {
    let catalog = std::fs::read_to_string(root.join(CATALOG))
        .with_context(|| format!("reading {CATALOG}"))?;
    let mut sources = Vec::new();
    for dir in SOURCE_DIRS {
        for entry in walkdir::WalkDir::new(root.join(dir))
            .into_iter()
            .filter_entry(|e| e.file_name() != "target")
        {
            let entry = entry?;
            let path = entry.path();
            if !entry.file_type().is_file() || path.extension().is_none_or(|e| e != "rs") {
                continue;
            }
            let relative = path
                .strip_prefix(root)
                .unwrap_or(path)
                .to_string_lossy()
                .replace('\\', "/");
            if NOT_READERS.iter().any(|(p, _)| *p == relative) || is_test_file(&relative) {
                continue;
            }
            let text =
                std::fs::read_to_string(path).with_context(|| format!("reading {relative}"))?;
            sources.push(non_test(&text));
        }
    }
    let unread = unread(&catalog, &sources);
    if unread.is_empty() {
        println!("profile switches: every one has a reader");
        return Ok(());
    }
    for name in &unread {
        eprintln!("POLICY: {CATALOG}: nothing outside tests reads {name}");
    }
    bail!(
        "{} profile switch(es) without a reader. Take them out of {CATALOG}, or read them \
         where they take effect",
        unread.len()
    )
}

/// The switch names `catalog` sets that no text in `sources` names. Pure, for testing.
pub fn unread(catalog: &str, sources: &[String]) -> Vec<String> {
    let mut unread: Vec<String> = profile_switches(catalog)
        .into_iter()
        .filter(|name| {
            let quoted = format!("\"{name}\"");
            !sources.iter().any(|text| text.contains(&quoted))
        })
        .collect();
    unread.sort();
    unread.dedup();
    unread
}

/// The keys of the profiles' `env` objects: `"LEONIDA_..."` followed by a colon.
/// Names in the `measured` text are never followed by one.
fn profile_switches(catalog: &str) -> Vec<String> {
    let mut names = Vec::new();
    let mut rest = catalog;
    while let Some(at) = rest.find("\"LEONIDA_") {
        rest = &rest[at + 1..];
        let end = rest
            .find(|c: char| !(c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_'))
            .unwrap_or(rest.len());
        let (name, after) = rest.split_at(end);
        if let Some(after) = after.strip_prefix('"')
            && after.trim_start().starts_with(':')
        {
            names.push(name.to_owned());
        }
    }
    names
}

fn is_test_file(path: &str) -> bool {
    let mut parts = path.split('/');
    let name = parts.next_back().unwrap_or(path);
    parts.any(|part| matches!(part, "tests" | "benches" | "examples"))
        || name == "tests.rs"
        || name.ends_with("_tests.rs")
}

/// `text` without line comments and without items under `#[cfg(test)]`: an item
/// ends at its `;`, or at the `}` indented as far as the line that opened it.
fn non_test(text: &str) -> String {
    let mut kept = String::new();
    let mut lines = text.lines();
    while let Some(line) = lines.next() {
        let trimmed = line.trim_start();
        if trimmed.starts_with("//") {
            continue;
        }
        if !(trimmed.starts_with("#[cfg(test)]") || trimmed.starts_with("#[cfg(all(test")) {
            kept.push_str(line);
            kept.push('\n');
            continue;
        }
        let Some(item) = lines.by_ref().find(|l| !l.trim_start().starts_with("#[")) else {
            break;
        };
        if item.trim_end().ends_with('{') {
            let close = format!("{}}}", &item[..item.len() - item.trim_start().len()]);
            lines.by_ref().find(|l| l.trim_end() == close);
        }
    }
    kept
}

#[cfg(test)]
mod tests {
    use super::{non_test, unread};

    /// Enforces the rule wherever tests run, as `repository_passes_policy` does.
    #[test]
    fn repository_profile_switches_have_readers() {
        super::run(&crate::workspace_root()).unwrap();
    }

    #[test]
    fn finds_switches_only_tests_or_comments_name() {
        let catalog = r#"{ "profiles": [{ "measured": "LEONIDA_TEXT=1 helped", "env": {
            "LEONIDA_READ": "1", "LEONIDA_TESTED" : "1", "LEONIDA_SAID": null } }] }"#;
        let source = "fn f() { var(\"LEONIDA_READ\"); }\n\
                      // var(\"LEONIDA_SAID\")\n\
                      #[cfg(test)]\n\
                      mod tests {\n    fn g() { var(\"LEONIDA_TESTED\"); }\n}\n\
                      fn h() {}\n";
        assert_eq!(
            unread(catalog, &[non_test(source)]),
            ["LEONIDA_SAID", "LEONIDA_TESTED"]
        );
    }

    #[test]
    fn keeps_code_after_a_test_item() {
        let source = "#[cfg(test)]\nuse x::y;\n#[cfg(all(test, windows))]\n#[test]\nfn t() {\n    \
                      a();\n}\nfn live() { var(\"LEONIDA_LIVE\"); }\n";
        assert_eq!(non_test(source), "fn live() { var(\"LEONIDA_LIVE\"); }\n");
    }
}
