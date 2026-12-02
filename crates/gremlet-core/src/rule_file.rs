//! The rule file (architecture section 20.2): Markdown with YAML front matter, the format of a
//! rule in a repository's `.gremlet/rules/<key>.md`.
//!
//! The front matter is read as the small part of YAML the format uses: `key: value` lines,
//! the `to` block with one dimension per indented line, plain, single-quoted, and double-quoted
//! scalars, flow lists (`[a, "b"]`) and block lists (`- a`), `true` and `false`, and
//! comments. Anything else, an unknown key, a `paths` dimension without `load: trigger`, and a
//! body over the size limit are errors, each with a reason a person can act on.

use serde_json::{Map, Value, json};

use crate::context::{BODY_LIMIT_BYTES, DESCRIPTION_LIMIT_CHARS, Selector};
use crate::model::LoadMode;

/// The folder a repository keeps its rules in.
pub const RULES_DIR: &str = ".gremlet/rules";
/// The longest key, which is the file's name without `.md`.
pub const KEY_LIMIT_CHARS: usize = 60;

/// A rule as its file states it.
#[derive(Clone, Debug, PartialEq)]
pub struct RuleFile {
    pub description: String,
    pub load_mode: LoadMode,
    /// The `to` block, as a stored selector.
    pub selector: Value,
    pub enabled: bool,
    pub body: String,
}

/// The rule key of a file in the rules folder: its name without `.md`, in lower case words
/// joined by hyphens.
pub fn key_of(file_name: &str) -> Result<String, String> {
    let Some(key) = file_name.strip_suffix(".md") else {
        return Err("a rule file's name ends in .md".to_owned());
    };
    let words_ok = !key.is_empty()
        && key.len() <= KEY_LIMIT_CHARS
        && key.split('-').all(|word| {
            !word.is_empty()
                && word
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
        });
    if !words_ok {
        return Err(format!(
            "the key {key:?} is not lower-case letters and digits in words joined by hyphens, at most {KEY_LIMIT_CHARS} characters"
        ));
    }
    Ok(key.to_owned())
}

/// Reads a rule file.
pub fn parse(text: &str) -> Result<RuleFile, String> {
    let text = text.replace("\r\n", "\n");
    let Some(rest) = text.strip_prefix("---\n") else {
        return Err("a rule file starts with a --- line and its front matter".to_owned());
    };
    let (front, body) = match rest.split_once("\n---\n") {
        Some((front, body)) => (front, body),
        None => match rest.strip_suffix("\n---") {
            Some(front) => (front, ""),
            None => return Err("the front matter has no closing --- line".to_owned()),
        },
    };
    let fields = front_matter(front)?;
    let mut description = None;
    let mut load_mode = LoadMode::Always;
    let mut selector = Value::Object(Map::new());
    let mut enabled = true;
    for (key, value) in fields {
        match (key.as_str(), value) {
            ("description", Field::Scalar(text)) => description = Some(text),
            ("load", Field::Scalar(text)) => {
                load_mode = text
                    .parse()
                    .map_err(|_| format!("load is always, index, or trigger, not {text:?}"))?;
            }
            ("to", Field::Map(dimensions)) => selector = Value::Object(dimensions),
            ("to", Field::Scalar(text)) if text.is_empty() => {}
            ("enabled", Field::Scalar(text)) => enabled = boolean("enabled", &text)?,
            ("lock", Field::Scalar(text)) => {
                if boolean("lock", &text)? {
                    return Err(
                        "lock is not available yet: leave it out or set it to false".to_owned()
                    );
                }
            }
            ("description" | "load" | "enabled" | "lock", _) => {
                return Err(format!("{key} takes one value"));
            }
            ("to", _) => {
                return Err("to is a block of dimensions, one per indented line".to_owned());
            }
            _ => {
                return Err(format!(
                    "unknown front-matter key {key:?}: the keys are description, load, to, lock, and enabled"
                ));
            }
        }
    }
    let description = description.ok_or("the front matter has no description")?;
    let length = description.chars().count();
    if length == 0 || length > DESCRIPTION_LIMIT_CHARS {
        return Err(format!(
            "the description is one line of 1 to {DESCRIPTION_LIMIT_CHARS} characters"
        ));
    }
    Selector::parse(&selector, load_mode)?;
    if body.trim().is_empty() {
        return Err("the rule has no text after its front matter".to_owned());
    }
    if body.len() > BODY_LIMIT_BYTES {
        return Err(format!(
            "the text is {} bytes, over the limit of {BODY_LIMIT_BYTES}",
            body.len()
        ));
    }
    Ok(RuleFile {
        description,
        load_mode,
        selector,
        enabled,
        body: body.to_owned(),
    })
}

fn boolean(key: &str, text: &str) -> Result<bool, String> {
    match text {
        "true" => Ok(true),
        "false" => Ok(false),
        _ => Err(format!("{key} is true or false, not {text:?}")),
    }
}

/// A top-level value: a scalar, a list, or the `to` block's dimensions.
enum Field {
    Scalar(String),
    /// A list, which no top-level key takes.
    List,
    Map(Map<String, Value>),
}

/// The top-level keys in order, each once.
fn front_matter(front: &str) -> Result<Vec<(String, Field)>, String> {
    let lines: Vec<(usize, &str)> = front
        .lines()
        .enumerate()
        .map(|(n, line)| (n + 2, line))
        .filter(|(_, line)| {
            let trimmed = line.trim();
            !trimmed.is_empty() && !trimmed.starts_with('#')
        })
        .collect();
    let mut fields: Vec<(String, Field)> = Vec::new();
    let mut at = 0;
    while at < lines.len() {
        let (number, line) = lines[at];
        if line.starts_with([' ', '\t']) {
            return Err(format!("line {number} is indented without a key above it"));
        }
        let (key, value) =
            key_value(line).ok_or_else(|| format!("line {number} is not key: value"))?;
        if fields.iter().any(|(seen, _)| *seen == key) {
            return Err(format!("{key} is given twice"));
        }
        at += 1;
        let nested: Vec<(usize, &str)> = lines[at..]
            .iter()
            .take_while(|(_, line)| line.starts_with([' ', '\t']))
            .copied()
            .collect();
        at += nested.len();
        let value = without_comment(value);
        let field = if nested.is_empty() {
            match value {
                "{}" => Field::Map(Map::new()),
                value if value.starts_with('[') => {
                    flow_list(value, number)?;
                    Field::List
                }
                value => Field::Scalar(scalar(value, number)?),
            }
        } else if !value.is_empty() {
            return Err(format!("line {number} has a value and an indented block"));
        } else if nested[0].1.trim_start().starts_with("- ") {
            block_list(&nested)?;
            Field::List
        } else {
            Field::Map(dimensions(&nested)?)
        };
        fields.push((key, field));
    }
    Ok(fields)
}

/// The text before an unquoted comment.
fn without_comment(text: &str) -> &str {
    let text = text.trim();
    if text.starts_with(['"', '\'']) {
        return text;
    }
    if text.starts_with('#') {
        return "";
    }
    text.find(" #").map_or(text, |at| text[..at].trim_end())
}

/// The `to` block: one dimension per line, each a list, flow or block.
fn dimensions(lines: &[(usize, &str)]) -> Result<Map<String, Value>, String> {
    let indent = |line: &str| line.len() - line.trim_start().len();
    let base = indent(lines[0].1);
    let mut map = Map::new();
    let mut at = 0;
    while at < lines.len() {
        let (number, line) = lines[at];
        if indent(line) != base {
            return Err(format!(
                "line {number} is not aligned with the dimension above it"
            ));
        }
        let (key, value) = key_value(line.trim_start())
            .ok_or_else(|| format!("line {number} is not dimension: [values]"))?;
        at += 1;
        let items: Vec<(usize, &str)> = lines[at..]
            .iter()
            .take_while(|(_, l)| indent(l) > base)
            .copied()
            .collect();
        at += items.len();
        let value = without_comment(value);
        let values = if items.is_empty() {
            if value.starts_with('[') {
                flow_list(value, number)?
            } else {
                vec![scalar(value, number)?]
            }
        } else if value.is_empty() {
            block_list(&items)?
        } else {
            return Err(format!("line {number} has values and an indented list"));
        };
        if map.contains_key(&key) {
            return Err(format!("the dimension {key} is given twice"));
        }
        map.insert(key, json!(values));
    }
    Ok(map)
}

fn block_list(lines: &[(usize, &str)]) -> Result<Vec<String>, String> {
    lines
        .iter()
        .map(|(number, line)| {
            let item = line
                .trim_start()
                .strip_prefix("- ")
                .ok_or_else(|| format!("line {number} is not a list item - value"))?;
            scalar(without_comment(item), *number)
        })
        .collect()
}

/// `key: rest`, with a key of letters, digits, and underscores.
fn key_value(line: &str) -> Option<(String, &str)> {
    let (key, rest) = line.split_once(':')?;
    let ok = !key.is_empty() && key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
    (ok && (rest.is_empty() || rest.starts_with([' ', '\t']))).then(|| (key.to_owned(), rest))
}

/// One scalar, plain or quoted, its comment already removed.
fn scalar(text: &str, number: usize) -> Result<String, String> {
    let text = text.trim();
    let (value, rest) = match text.chars().next() {
        Some('"') => double_quoted(&text[1..], number)?,
        Some('\'') => single_quoted(&text[1..], number)?,
        _ => {
            if text.starts_with(['[', '{', '&', '*', '!', '|', '>', '%', '@', '\u{60}'])
                || text.starts_with("- ")
                || text.contains(": ")
            {
                return Err(format!(
                    "line {number} holds YAML this format does not take: {text:?}"
                ));
            }
            return Ok(text.to_owned());
        }
    };
    let rest = rest.trim();
    if !rest.is_empty() && !rest.starts_with('#') {
        return Err(format!("line {number} has text after a quoted value"));
    }
    Ok(value)
}

fn double_quoted(text: &str, number: usize) -> Result<(String, &str), String> {
    let mut value = String::new();
    let mut chars = text.char_indices();
    while let Some((at, c)) = chars.next() {
        match c {
            '"' => return Ok((value, &text[at + 1..])),
            '\\' => match chars.next().map(|(_, c)| c) {
                Some('"') => value.push('"'),
                Some('\\') => value.push('\\'),
                Some('n') => value.push('\n'),
                Some('t') => value.push('\t'),
                _ => {
                    return Err(format!(
                        "line {number} has an escape this format does not take"
                    ));
                }
            },
            c => value.push(c),
        }
    }
    Err(format!("line {number} has an unclosed quote"))
}

fn single_quoted(text: &str, number: usize) -> Result<(String, &str), String> {
    let mut value = String::new();
    let mut chars = text.char_indices().peekable();
    while let Some((at, c)) = chars.next() {
        if c == '\'' {
            if chars.peek().is_some_and(|(_, next)| *next == '\'') {
                chars.next();
                value.push('\'');
                continue;
            }
            return Ok((value, &text[at + 1..]));
        }
        value.push(c);
    }
    Err(format!("line {number} has an unclosed quote"))
}

/// `[a, "b", 'c']`, its comment already removed.
fn flow_list(text: &str, number: usize) -> Result<Vec<String>, String> {
    let inner = text
        .strip_prefix('[')
        .ok_or_else(|| format!("line {number} is not a list"))?;
    let mut items = Vec::new();
    let mut rest = inner.trim_start();
    if let Some(after) = rest.strip_prefix(']') {
        return finish(after, items, number);
    }
    loop {
        let (item, after) = match rest.chars().next() {
            Some('"') => double_quoted(&rest[1..], number)?,
            Some('\'') => single_quoted(&rest[1..], number)?,
            _ => {
                let end = rest
                    .find([',', ']'])
                    .ok_or_else(|| format!("line {number} has an unclosed list"))?;
                let item = rest[..end].trim();
                if item.is_empty() || item.starts_with(['[', '{']) {
                    return Err(format!("line {number} has an empty or nested list item"));
                }
                (item.to_owned(), &rest[end..])
            }
        };
        items.push(item);
        let after = after.trim_start();
        if let Some(next) = after.strip_prefix(',') {
            rest = next.trim_start();
        } else if let Some(after) = after.strip_prefix(']') {
            return finish(after, items, number);
        } else {
            return Err(format!("line {number} has an unclosed list"));
        }
    }
}

fn finish(after: &str, items: Vec<String>, number: usize) -> Result<Vec<String>, String> {
    if !after.trim().is_empty() {
        return Err(format!("line {number} has text after a list"));
    }
    Ok(items)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_architecture_s_example_reads_as_a_trigger_rule() {
        let file = parse(
            "---\n\
             description: How errors are typed and propagated in the Rust crates   # one line\n\
             load: trigger                       # always | index | trigger\n\
             to:                                 # the addressee\n\
             \x20 disciplines: [engineering]\n\
             \x20 roles: [developer, qa]\n\
             \x20 labels:\n\
             \x20   - bug\n\
             \x20 paths: [\"crates/**/*.rs\"]         # only with load: trigger\n\
             lock: false\n\
             enabled: true\n\
             ---\n\
             Errors are thiserror enums per crate.\n",
        )
        .unwrap();
        assert_eq!(
            file.description,
            "How errors are typed and propagated in the Rust crates"
        );
        assert_eq!(file.load_mode, LoadMode::Trigger);
        assert_eq!(
            file.selector,
            json!({ "disciplines": ["engineering"], "roles": ["developer", "qa"],
                "labels": ["bug"], "paths": ["crates/**/*.rs"] })
        );
        assert!(file.enabled);
        assert_eq!(file.body, "Errors are thiserror enums per crate.\n");
    }

    #[test]
    fn a_minimal_rule_is_always_loaded_for_everyone() {
        let file = parse("---\ndescription: 'Say ''hello'''\n---\nHello.\n").unwrap();
        assert_eq!(file.description, "Say 'hello'");
        assert_eq!(file.load_mode, LoadMode::Always);
        assert_eq!(file.selector, json!({}));
        assert!(file.enabled);
    }

    #[test]
    fn every_invalid_file_is_rejected_with_a_reason() {
        let long = format!("---\ndescription: {}\n---\nHi\n", "d".repeat(201));
        let big = format!(
            "---\ndescription: x\n---\n{}",
            "b".repeat(BODY_LIMIT_BYTES + 1)
        );
        let cases = [
            ("no front matter", "Hello\n", "starts with a --- line"),
            ("unclosed", "---\ndescription: x\nHello\n", "no closing ---"),
            (
                "unknown key",
                "---\ndescription: x\ncolour: red\n---\nHi\n",
                "unknown front-matter key \"colour\"",
            ),
            (
                "no description",
                "---\nload: index\n---\nHi\n",
                "no description",
            ),
            ("long description", long.as_str(), "1 to 200"),
            (
                "bad load",
                "---\ndescription: x\nload: sometimes\n---\nHi\n",
                "always, index, or trigger",
            ),
            (
                "paths without trigger",
                "---\ndescription: x\nto:\n  paths: [src/**]\n---\nHi\n",
                "paths",
            ),
            (
                "unknown dimension",
                "---\ndescription: x\nto:\n  colour: [red]\n---\nHi\n",
                "colour",
            ),
            (
                "lock",
                "---\ndescription: x\nlock: true\n---\nHi\n",
                "lock is not available",
            ),
            (
                "anchors",
                "---\ndescription: &a x\n---\nHi\n",
                "does not take",
            ),
            ("empty body", "---\ndescription: x\n---\n\n", "no text"),
            (
                "twice",
                "---\ndescription: x\ndescription: y\n---\nHi\n",
                "given twice",
            ),
            ("big", big.as_str(), "over the limit"),
        ];
        for (name, text, reason) in cases {
            let error = parse(text).expect_err(name);
            assert!(error.contains(reason), "{name}: {error}");
        }
    }

    #[test]
    fn a_key_is_the_file_name_in_lower_case_words() {
        assert_eq!(key_of("deploy-steps.md").unwrap(), "deploy-steps");
        let long = format!("{}.md", "k".repeat(61));
        for bad in [
            "Deploy.md",
            "deploy.txt",
            ".md",
            "a--b.md",
            "-a.md",
            "a b.md",
            long.as_str(),
        ] {
            assert!(key_of(bad).is_err(), "{bad}");
        }
    }
}
