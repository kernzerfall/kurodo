//! The small markup language used inside fields.
//!
//! | source         | HTML sent to Anki                   | plain text (search, lists) |
//! |----------------|-------------------------------------|----------------------------|
//! | `[base\|ruby]`  | `<ruby>base<rt>ruby</rt></ruby>`    | `base`                     |
//! | `<<text>>`     | `<b class="hl">text</b>`            | `text`                     |
//! | newline        | `<br>` (in every field)             | newline                    |
//!
//! Ruby annotations are what furigana (`[漢字|かんじ]`), pinyin (`[汉字|hànzì]`)
//! or any other reading aid above the text use. The highlight marks e.g. the
//! word being learned inside an example; style `b.hl` in the note type's CSS.
//!
//! Rules apply only to fields marked `markup=#true` in `notetype.kdl`.
//! To add a rule, append a row to [`RULES`]; style its HTML in the note
//! type's CSS.

use std::sync::LazyLock;

use regex::Regex;

struct Rule {
    /// Regex matched against the field's source text.
    pattern: &'static str,
    /// Replacement producing HTML (`$1`, `$2` are capture groups).
    html: &'static str,
    /// Replacement producing plain text for searching and listing.
    plain: &'static str,
}

const RULES: &[Rule] = &[
    // ruby annotation (furigana, pinyin, …): [base|ruby]
    Rule { pattern: r"\[([^|\[\]]+)\|([^\[\]]+)\]", html: "<ruby>${1}<rt>${2}</rt></ruby>", plain: "${1}" },
    // highlight, e.g. the word being learned inside an example: <<…>>
    Rule { pattern: r"<<(.+?)>>", html: r#"<b class="hl">${1}</b>"#, plain: "${1}" },
];

static COMPILED: LazyLock<Vec<(Regex, &'static Rule)>> = LazyLock::new(|| {
    RULES.iter().map(|rule| (Regex::new(rule.pattern).expect("markup rule regex"), rule)).collect()
});

static HTML_TAG: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"<[^>]+>").unwrap());

/// Field source text → the HTML stored in Anki.
pub fn to_html(text: &str, markup: bool) -> String {
    let text = text.trim_matches('\n');
    let text = match markup {
        true => apply(text, |rule| rule.html),
        false => text.to_owned(),
    };
    text.replace('\n', "<br>")
}

/// Field source text → readable plain text (markup and HTML tags removed).
pub fn to_plain(text: &str) -> String {
    let text = apply(text, |rule| rule.plain);
    HTML_TAG.replace_all(&text, "").into_owned()
}

fn apply(text: &str, replacement: impl Fn(&Rule) -> &'static str) -> String {
    COMPILED
        .iter()
        .fold(text.to_owned(), |text, (regex, rule)| regex.replace_all(&text, replacement(rule)).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ruby_is_not_tied_to_japanese() {
        assert_eq!(
            to_html("[汉字|hànzì] and [colour|BrE]", true),
            "<ruby>汉字<rt>hànzì</rt></ruby> and <ruby>colour<rt>BrE</rt></ruby>"
        );
    }

    #[test]
    fn renders_ruby_and_highlights() {
        assert_eq!(
            to_html("[去年|きょねん]に<<比べて>>、\n", true),
            r#"<ruby>去年<rt>きょねん</rt></ruby>に<b class="hl">比べて</b>、"#
        );
    }

    #[test]
    fn leaves_plain_fields_alone_except_newlines() {
        assert_eq!(to_html("\na [b|c]\nd\n", false), "a [b|c]<br>d");
    }

    #[test]
    fn plain_text_drops_markup() {
        assert_eq!(to_plain("<<付き合って>>[下|くだ]さい<br>"), "付き合って下さい");
    }
}
