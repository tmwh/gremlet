//! Drive paths as a workspace's disk holds them (section 8.8).

/// Names Windows reserves for devices, whatever their extension or case.
const DEVICE_NAMES: [&str; 22] = [
    "con", "prn", "aux", "nul", "com1", "com2", "com3", "com4", "com5", "com6", "com7", "com8",
    "com9", "lpt1", "lpt2", "lpt3", "lpt4", "lpt5", "lpt6", "lpt7", "lpt8", "lpt9",
];

/// Characters Windows refuses in a file or folder name.
const FORBIDDEN: [char; 7] = [':', '*', '?', '"', '<', '>', '|'];

/// Whether every operating system a worker runs on can hold a file at this Drive path: no
/// segment is a reserved device name such as `nul` or `CON.txt`, or holds `:`, `*`, `?`,
/// `"`, `<`, `>`, or `|`. A Drive file that fails it stays out of every workspace and is read
/// through `drive_read`.
pub fn portable(path: &str) -> bool {
    path.split('/').all(|segment| {
        let stem = segment.split('.').next().unwrap_or_default();
        !segment.contains(FORBIDDEN)
            && !DEVICE_NAMES
                .iter()
                .any(|name| stem.eq_ignore_ascii_case(name))
    })
}

#[cfg(test)]
mod tests {
    use super::portable;

    #[test]
    fn device_names_and_forbidden_characters_are_not_portable() {
        for path in [
            "nul",
            "nul.txt",
            "CON",
            "notes/Aux.tar.gz",
            "com9/plan.md",
            "LPT1.log",
            "a:b.md",
            "what?.md",
            "x/\"quoted\".md",
            "a<b>.md",
            "pipe|d.md",
            "star*.md",
        ] {
            assert!(!portable(path), "{path}");
        }
        for path in [
            "plan.md",
            "notes/console.md",
            "com10.md",
            "null.txt",
            "lpt.md",
            "a-b_c.d.md",
        ] {
            assert!(portable(path), "{path}");
        }
    }
}
