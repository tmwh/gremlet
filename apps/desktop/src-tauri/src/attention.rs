//! What the webview reports about the member's open asks, and what the shell
//! does with it. The webview already reads the inbox and the change feed with
//! the member's session; it hands the result to this process, which holds no
//! credential of its own. Everything it sends is untrusted: this module bounds
//! it before anything reaches a notification or a menu.

use std::collections::HashSet;
use std::time::{Duration, Instant};

use serde::Deserialize;

/// The most asks the tray lists and the most the webview may send.
pub const MAX_ASKS: usize = 5;
const MAX_ID: usize = 64;
const MAX_TITLE: usize = 120;
const MAX_KEY: usize = 16;
const MAX_COUNT: u32 = 100_000;
const MAX_WORKING: u32 = 10_000;

/// How long after a notification the app coming forward counts as a click on it.
const CLICK_WINDOW: Duration = Duration::from_secs(30);

/// One open ask: a card in Needs you that is about an issue.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub struct Ask {
    /// The notification's id; the same ask is never notified twice.
    pub id: String,
    /// The issue's key, such as WEB-12.
    pub key: String,
    /// What it asks, in one line.
    pub title: String,
}

/// The webview's view of what needs the member.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
pub struct Report {
    /// The newest open asks, at most [`MAX_ASKS`].
    pub asks: Vec<Ask>,
    /// How many notifications need the member in all.
    pub count: u32,
    /// How many issues are being worked on now.
    pub working: u32,
}

fn issue_key(key: &str) -> bool {
    let Some((team, number)) = key.split_once('-') else {
        return false;
    };
    key.len() <= MAX_KEY
        && (1..=10).contains(&team.len())
        && team
            .bytes()
            .all(|byte| byte.is_ascii_uppercase() || byte.is_ascii_digit())
        && team
            .bytes()
            .next()
            .is_some_and(|byte| byte.is_ascii_uppercase())
        && (1..=9).contains(&number.len())
        && number.bytes().all(|byte| byte.is_ascii_digit())
}

/// Notification and menu text: one line, no control or direction-override
/// characters and no angle brackets, so nothing that looks like markup reaches the operating system.
fn plain(text: &str) -> String {
    let kept: String = text
        .chars()
        .map(|c| if c.is_control() || matches!(c, '<' | '>' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}') { ' ' } else { c })
        .collect();
    let line = kept.split_whitespace().collect::<Vec<_>>().join(" ");
    match line.char_indices().nth(MAX_TITLE) {
        Some((end, _)) => format!("{}…", line[..end].trim_end()),
        None => line,
    }
}

impl Report {
    /// Check a report from the webview and make its text safe to show.
    pub fn checked(self) -> Result<Self, String> {
        if self.asks.len() > MAX_ASKS {
            return Err(format!("at most {MAX_ASKS} asks"));
        }
        if self.count > MAX_COUNT || self.working > MAX_WORKING {
            return Err("a count is out of range".to_owned());
        }
        let mut asks = Vec::with_capacity(self.asks.len());
        for ask in self.asks {
            let id_ok = !ask.id.is_empty()
                && ask.id.len() <= MAX_ID
                && ask
                    .id
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
            if !id_ok || !issue_key(&ask.key) {
                return Err("an ask has an invalid id or issue key".to_owned());
            }
            let title = plain(&ask.title);
            asks.push(Ask {
                title: if title.is_empty() {
                    ask.key.clone()
                } else {
                    title
                },
                ..ask
            });
        }
        Ok(Self { asks, ..self })
    }
}

/// The last report, which asks were already announced, and an issue the
/// member may be about to open by clicking a notification.
#[derive(Default)]
pub struct Attention {
    report: Report,
    seen: Option<HashSet<String>>,
    announced: Option<(String, Instant)>,
}

impl Attention {
    /// Take a checked report and return the asks to announce. The first report
    /// after the app starts only records what is already open.
    pub fn update(&mut self, report: Report) -> Vec<Ask> {
        let ids: HashSet<String> = report.asks.iter().map(|ask| ask.id.clone()).collect();
        let fresh = match &self.seen {
            None => Vec::new(),
            Some(seen) => report
                .asks
                .iter()
                .filter(|ask| !seen.contains(&ask.id))
                .cloned()
                .collect(),
        };
        self.seen = Some(ids);
        self.report = report;
        fresh
    }

    pub fn report(&self) -> &Report {
        &self.report
    }

    /// Remember the issue of the notification just shown.
    pub fn announce(&mut self, key: &str) {
        self.announced = Some((key.to_owned(), Instant::now()));
    }

    /// The issue to open now that the app came forward, if a notification was
    /// shown a moment ago. Taken once.
    pub fn take_announced(&mut self) -> Option<String> {
        let (key, at) = self.announced.take()?;
        (at.elapsed() <= CLICK_WINDOW).then_some(key)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ask(id: &str, key: &str, title: &str) -> Ask {
        Ask {
            id: id.to_owned(),
            key: key.to_owned(),
            title: title.to_owned(),
        }
    }

    fn report(asks: Vec<Ask>) -> Report {
        Report {
            asks,
            count: 1,
            working: 0,
        }
    }

    #[test]
    fn accepts_issue_keys_and_nothing_else() {
        for good in ["WEB-12", "A-1", "TMW2-178"] {
            assert!(issue_key(good), "{good}");
        }
        for bad in [
            "",
            "web-12",
            "WEB-",
            "-12",
            "WEB-12x",
            "WEB_12",
            "2WEB-1",
            "WEB-1234567890",
            "WEB-1\n",
            "<b>-1",
        ] {
            assert!(!issue_key(bad), "{bad:?}");
        }
    }

    #[test]
    fn rejects_what_is_out_of_bounds() {
        let many = (0..=MAX_ASKS)
            .map(|i| ask(&i.to_string(), "WEB-1", "x"))
            .collect();
        assert!(report(many).checked().is_err());
        assert!(report(vec![ask("a b", "WEB-1", "x")]).checked().is_err());
        assert!(report(vec![ask("", "WEB-1", "x")]).checked().is_err());
        assert!(
            report(vec![ask(&"a".repeat(MAX_ID + 1), "WEB-1", "x")])
                .checked()
                .is_err()
        );
        assert!(report(vec![ask("a", "nope", "x")]).checked().is_err());
        let mut huge = report(vec![]);
        huge.count = MAX_COUNT + 1;
        assert!(huge.checked().is_err());
        let mut busy = report(vec![]);
        busy.working = MAX_WORKING + 1;
        assert!(busy.checked().is_err());
    }

    #[test]
    fn text_carries_no_markup_or_line_breaks() {
        let checked = report(vec![ask("a", "WEB-1", "<b>Deploy</b>\n  now\u{7}\u{202e}")])
            .checked()
            .expect("valid");
        assert_eq!(checked.asks[0].title, "b Deploy /b now");
        let long = report(vec![ask("a", "WEB-1", &"é".repeat(500))])
            .checked()
            .expect("valid");
        assert_eq!(long.asks[0].title.chars().count(), MAX_TITLE + 1);
        let empty = report(vec![ask("a", "WEB-1", " <> ")])
            .checked()
            .expect("valid");
        assert_eq!(empty.asks[0].title, "WEB-1");
    }

    #[test]
    fn announces_only_asks_it_has_not_seen_after_the_first_report() {
        let mut attention = Attention::default();
        assert!(
            attention
                .update(report(vec![ask("a", "WEB-1", "x")]))
                .is_empty()
        );
        let fresh = attention.update(report(vec![ask("b", "WEB-2", "y"), ask("a", "WEB-1", "x")]));
        assert_eq!(fresh, vec![ask("b", "WEB-2", "y")]);
        assert!(
            attention
                .update(report(vec![ask("b", "WEB-2", "y")]))
                .is_empty()
        );
        assert_eq!(attention.report().asks.len(), 1);
    }

    #[test]
    fn a_click_opens_the_announced_issue_once() {
        let mut attention = Attention::default();
        assert_eq!(attention.take_announced(), None);
        attention.announce("WEB-2");
        assert_eq!(attention.take_announced().as_deref(), Some("WEB-2"));
        assert_eq!(attention.take_announced(), None);
        attention.announced = Some((
            "WEB-3".to_owned(),
            Instant::now() - CLICK_WINDOW - Duration::from_secs(1),
        ));
        assert_eq!(attention.take_announced(), None);
    }
}
