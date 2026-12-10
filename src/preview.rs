//! The Markdown preview: parsing editor text into renderable items, the
//! preview's look, and where a clicked link should go.
//!
//! Rendering uses iced's built-in `markdown` widget (`CommonMark` plus GFM
//! tables, strikethrough and task lists; fenced code is syntax highlighted).
//! iced 0.14's parser mishandles indented code blocks (it emits an empty code
//! block and spills the code into the next paragraph), so [`preview_source`]
//! rewrites top-level indented code blocks as fenced ones before parsing. The
//! rewrite affects only the preview, never the document text.

use std::borrow::Cow;
use std::ops::Range;
use std::path::Path;

use iced::Theme;
use iced::widget::markdown;
use pulldown_cmark::{CodeBlockKind, Event, Options, Parser, Tag, TagEnd};

/// The base text size of the preview, in logical pixels.
pub const TEXT_SIZE: f32 = 16.0;

/// Parses editor text into preview content.
#[must_use]
pub fn parse(text: &str) -> markdown::Content {
    markdown::Content::parse(&preview_source(text))
}

/// The rendering settings for the preview.
#[must_use]
pub fn settings() -> markdown::Settings {
    // The light palette's primary blue reads well on light and dark backgrounds.
    markdown::Settings::with_text_size(
        TEXT_SIZE,
        markdown::Style::from_palette(Theme::Light.palette()),
    )
}

/// Returns `text` with top-level indented code blocks rewritten as fenced
/// code blocks, so iced's parser renders them as code.
///
/// Indented code blocks nested in lists or block quotes are left alone.
#[must_use]
pub fn preview_source(text: &str) -> Cow<'_, str> {
    let options = Options::ENABLE_TABLES
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_YAML_STYLE_METADATA_BLOCKS
        | Options::ENABLE_PLUSES_DELIMITED_METADATA_BLOCKS;

    let mut depth = 0_usize;
    let mut code: Option<String> = None;
    let mut blocks: Vec<(Range<usize>, String)> = Vec::new();

    for (event, range) in Parser::new_ext(text, options).into_offset_iter() {
        match event {
            Event::Start(Tag::BlockQuote(_) | Tag::List(_)) => depth += 1,
            Event::End(TagEnd::BlockQuote(_) | TagEnd::List(_)) => depth -= 1,
            Event::Start(Tag::CodeBlock(CodeBlockKind::Indented)) if depth == 0 => {
                code = Some(String::new());
            }
            Event::Text(chunk) => {
                if let Some(code) = &mut code {
                    code.push_str(&chunk);
                }
            }
            Event::End(TagEnd::CodeBlock) => {
                if let Some(code) = code.take() {
                    blocks.push((range, code));
                }
            }
            _ => {}
        }
    }

    if blocks.is_empty() {
        return Cow::Borrowed(text);
    }

    let mut output = String::with_capacity(text.len() + blocks.len() * 8);
    let mut copied = 0;
    for (range, code) in blocks {
        // The block's range may start after its indentation; take the whole line.
        let start = text[..range.start]
            .rfind('\n')
            .map_or(0, |newline| newline + 1);
        let fence = "`".repeat(longest_backtick_run(&code).max(2) + 1);

        output.push_str(&text[copied..start]);
        output.push_str(&fence);
        output.push('\n');
        output.push_str(&code);
        if !code.ends_with('\n') {
            output.push('\n');
        }
        output.push_str(&fence);
        output.push('\n');
        copied = range.end.max(start);
    }
    output.push_str(&text[copied..]);

    Cow::Owned(output)
}

fn longest_backtick_run(text: &str) -> usize {
    text.split(|c| c != '`').map(str::len).max().unwrap_or(0)
}

/// Where a link clicked in the preview should be opened, if anywhere.
///
/// - URLs with a scheme (`https:`, `mailto:`, `file:`, ...) open as they are,
///   undecoded: the browser or the system's opener reads them.
/// - In-page anchors (`#section`) and empty links go nowhere.
/// - Other links are file paths, resolved against `base` (the directory of
///   the document) when relative; `None` if relative and there is no base.
///   A `?query` and a `#fragment` are cut off first (`guide.md#setup` opens
///   `guide.md`; a link that is only a query goes nowhere), then
///   percent-escapes are decoded (see `percent_decode`), so `my%20file.md`
///   opens `my file.md` and `%23` is a `#` in the file name. A decoded `/`
///   or `\` (`%2F`, `%5C`) is a path character like a typed one; `..` is
///   allowed. A target that would contain a NUL character goes nowhere.
#[must_use]
pub fn link_target(link: &str, base: Option<&Path>) -> Option<String> {
    let link = link.trim();
    if link.is_empty() || link.starts_with('#') {
        return None;
    }
    if has_scheme(link) {
        return Some(link.to_owned());
    }

    // Split before decoding, so an encoded `#` or `?` stays in the name.
    let path = link.split(['#', '?']).next().unwrap_or(link);
    if path.is_empty() {
        return None;
    }
    let path = percent_decode(path);
    if path.contains('\0') {
        return None;
    }
    // Links separate folders with `/`. Windows accepts both separators, but
    // joined to a base such as `C:\docs` that gives a mixed `C:\docs\a/b.md`,
    // which some programs that open it do not understand: use `\` throughout.
    let path = if cfg!(windows) {
        Cow::Owned(path.replace('/', "\\"))
    } else {
        path
    };
    let path = Path::new(path.as_ref());
    if path.is_absolute() {
        Some(path.display().to_string())
    } else {
        base.map(|base| base.join(path).display().to_string())
    }
}

/// Decodes the percent-escapes in a link's path (`%20` is a space).
///
/// Each `%` followed by two hex digits (either case) becomes that byte. A `%`
/// without two hex digits after it (`%zz`, a trailing `%`) stays as it is,
/// and `+` stays a `+`. If the decoded bytes are not UTF-8, the text is
/// returned undecoded: a file name is taken literally rather than guessed.
fn percent_decode(text: &str) -> Cow<'_, str> {
    if !text.contains('%') {
        return Cow::Borrowed(text);
    }
    let bytes = text.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        let byte = bytes[index];
        if byte == b'%'
            && let Some(high) = bytes.get(index + 1).copied().and_then(hex_digit)
            && let Some(low) = bytes.get(index + 2).copied().and_then(hex_digit)
        {
            decoded.push(high << 4 | low);
            index += 3;
        } else {
            decoded.push(byte);
            index += 1;
        }
    }
    String::from_utf8(decoded).map_or(Cow::Borrowed(text), Cow::Owned)
}

/// The value of an ASCII hex digit.
fn hex_digit(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

/// Whether `link` starts with a URL scheme such as `https:`.
///
/// Single letters are not schemes, so Windows paths like `C:\x` are not URLs.
fn has_scheme(link: &str) -> bool {
    let Some((scheme, _)) = link.split_once(':') else {
        return false;
    };
    let mut chars = scheme.chars();
    scheme.len() > 1
        && chars.next().is_some_and(|c| c.is_ascii_alphabetic())
        && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
}

/// The plain text of parsed items, one block per line, for tests.
#[cfg(test)]
pub(crate) fn plain_text(items: &[markdown::Item]) -> String {
    use markdown::{Bullet, Item};

    fn text(text: &markdown::Text) -> String {
        text.spans(markdown::Style::from_palette(Theme::Light.palette()))
            .iter()
            .map(|span| span.text.as_ref())
            .collect()
    }

    let mut lines = Vec::new();
    for item in items {
        match item {
            Item::Heading(_, t) | Item::Paragraph(t) => lines.push(text(t)),
            Item::CodeBlock { code, .. } => lines.push(code.trim_end().to_owned()),
            Item::List { bullets, .. } => {
                for bullet in bullets {
                    let (Bullet::Point { items } | Bullet::Task { items, .. }) = bullet;
                    lines.push(plain_text(items));
                }
            }
            Item::Image { alt, .. } => lines.push(text(alt)),
            Item::Quote(items) => lines.push(plain_text(items)),
            Item::Rule => lines.push("---".to_owned()),
            Item::Table { columns, .. } => {
                for column in columns {
                    lines.push(plain_text(&column.header));
                }
            }
        }
    }
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use markdown::{Bullet, Item};
    use std::path::PathBuf;

    fn items(text: &str) -> Vec<Item> {
        parse(text).items().to_vec()
    }

    #[test]
    fn commonmark_basics() {
        let items = items("# Title\n\nSome *emphasis* and **strong**.\n\n> quoted\n\n---\n");
        assert!(matches!(items[0], Item::Heading(..)));
        assert!(matches!(items[2], Item::Quote(_)));
        assert!(matches!(items[3], Item::Rule));
        assert_eq!(
            plain_text(&items),
            "Title\nSome emphasis and strong.\nquoted\n---"
        );
    }

    #[test]
    fn gfm_extensions() {
        let items = items(
            "| a | b |\n|---|--:|\n| 1 | 2 |\n\n~~gone~~\n\n- [x] done\n- [ ] todo\n\n```rust\nfn main() {}\n```\n",
        );

        let Item::Table { columns, .. } = &items[0] else {
            panic!("table expected: {items:?}");
        };
        assert_eq!(columns.len(), 2);
        assert_eq!(plain_text(&columns[1].header), "b");

        assert!(matches!(items[1], Item::Paragraph(_)));
        assert_eq!(plain_text(&items[1..2]), "gone");

        let Item::List { bullets, .. } = &items[2] else {
            panic!("list expected");
        };
        assert!(matches!(bullets[0], Bullet::Task { done: true, .. }));
        assert!(matches!(bullets[1], Bullet::Task { done: false, .. }));

        let Item::CodeBlock { language, code, .. } = &items[3] else {
            panic!("code block expected");
        };
        assert_eq!(language.as_deref(), Some("rust"));
        assert_eq!(code, "fn main() {}\n");
    }

    #[test]
    fn indented_code_becomes_fenced() {
        let text = "para\n\n    let x = 1;\n    let y = 2;\n\nnext\n";
        assert_eq!(
            preview_source(text),
            "para\n\n```\nlet x = 1;\nlet y = 2;\n```\n\nnext\n"
        );

        let items = items(text);
        assert_eq!(items.len(), 3, "{items:?}");
        assert!(
            matches!(&items[1], Item::CodeBlock { code, .. } if code == "let x = 1;\nlet y = 2;\n")
        );
        assert_eq!(plain_text(&items[2..]), "next");
    }

    #[test]
    fn indented_code_at_end_without_newline() {
        assert_eq!(preview_source("    code"), "```\ncode\n```\n");
    }

    #[test]
    fn indented_code_containing_fences_uses_a_longer_fence() {
        assert_eq!(preview_source("    ```\n    x\n"), "````\n```\nx\n````\n");
    }

    #[test]
    fn nested_indented_code_and_plain_text_are_untouched() {
        for text in [
            "- item\n\n      code\n",
            "> quote\n>\n>     code\n",
            "plain *text*\n",
        ] {
            assert!(matches!(preview_source(text), Cow::Borrowed(t) if t == text));
        }
    }

    #[test]
    fn settings_use_the_preview_text_size() {
        let settings = settings();
        assert!((settings.text_size.0 - TEXT_SIZE).abs() < f32::EPSILON);
        assert!(settings.h1_size.0 > settings.text_size.0);
    }

    #[test]
    fn links_with_schemes_open_as_is() {
        for link in [
            "https://iced.rs",
            "mailto:me@example.com",
            "file:///tmp/x",
            "git+ssh://h/r",
        ] {
            assert_eq!(link_target(link, None).as_deref(), Some(link));
        }
    }

    #[test]
    fn anchors_and_empty_links_go_nowhere() {
        assert_eq!(link_target("#usage", Some(Path::new("/docs"))), None);
        assert_eq!(link_target("  ", Some(Path::new("/docs"))), None);
    }

    #[test]
    fn relative_links_resolve_against_the_document_directory() {
        let base = std::env::temp_dir().join("docs");
        let target = |link| link_target(link, Some(&base));
        let expected = |path: PathBuf| Some(path.display().to_string());
        assert_eq!(
            target("guide/intro.md#setup"),
            expected(base.join("guide").join("intro.md"))
        );
        assert_eq!(
            target("../other/notes.md?x=1"),
            expected(base.join("..").join("other").join("notes.md"))
        );
        assert_eq!(target("intro.md"), expected(base.join("intro.md")));
        assert_eq!(link_target("intro.md?x=1", None), None);
    }

    #[test]
    fn percent_escapes_in_file_links_are_decoded() {
        let base = std::env::temp_dir().join("docs");
        let names: &[(&str, &str)] = &[
            // Spaces, UTF-8, hex digits in either case.
            ("my%20file.md", "my file.md"),
            ("caf%C3%A9.md", "caf\u{e9}.md"),
            ("caf%c3%A9.md", "caf\u{e9}.md"),
            ("%41%62c.md", "Abc.md"),
            // Malformed escapes stay as written.
            ("100%.md", "100%.md"),
            ("a%zz.md", "a%zz.md"),
            ("a%2.md", "a%2.md"),
            ("a%2", "a%2"),
            ("a%", "a%"),
            ("%%20x.md", "% x.md"),
            ("a%\u{e9}.md", "a%\u{e9}.md"),
            // Bytes that are not UTF-8: the whole name is taken literally.
            ("a%FF%20b.md", "a%FF%20b.md"),
            ("a%C3.md", "a%C3.md"),
            // Encoded `#`, `?` and `%` are part of the name, decoded once.
            ("%23.md", "#.md"),
            ("what%3F.md", "what?.md"),
            ("100%25.md", "100%.md"),
            ("a%2523.md", "a%23.md"),
            // The query and fragment are cut off before decoding.
            ("guide.md#install", "guide.md"),
            ("a%20b.md?x=1#y", "a b.md"),
            ("a.md#x%20y", "a.md"),
            ("a.md?q=%23#f", "a.md"),
            ("a%23b.md#c", "a#b.md"),
            // `+` is not a space in a path.
            ("a+b.md", "a+b.md"),
        ];
        for &(link, name) in names {
            assert_eq!(
                link_target(link, Some(&base)),
                Some(base.join(name).display().to_string()),
                "{link}"
            );
        }

        // Decoded separators and `..` are path characters like typed ones.
        let expected = |path: PathBuf| Some(path.display().to_string());
        assert_eq!(
            link_target("sub%2Fnotes%20one.md", Some(&base)),
            expected(base.join("sub").join("notes one.md"))
        );
        assert_eq!(
            link_target("%2E%2E/x.md", Some(&base)),
            expected(base.join("..").join("x.md"))
        );
        let backslash = link_target("sub%5Cx.md", Some(&base));
        if cfg!(windows) {
            assert_eq!(backslash, expected(base.join("sub").join("x.md")));
        } else {
            assert_eq!(backslash, expected(base.join("sub\\x.md")));
        }
    }

    #[test]
    fn file_links_with_nul_or_only_a_query_go_nowhere() {
        let base = Some(Path::new("/docs"));
        for link in ["a%00b.md", "%00", "?x=1", "?a%20b"] {
            assert_eq!(link_target(link, base), None, "{link}");
        }
    }

    #[test]
    fn urls_keep_their_escapes() {
        for link in [
            "https://example.com/a%20b?q=%23#x%20y",
            "mailto:me%40example.com",
            "file:///tmp/my%20file.md",
            "custom+app:a%00b",
        ] {
            assert_eq!(link_target(link, None).as_deref(), Some(link));
        }
    }

    /// Unix paths: `/` starts an absolute path, and a single-letter "scheme"
    /// is just part of a file name. Only true on Unix.
    #[cfg(unix)]
    #[test]
    fn absolute_paths_and_drive_letters() {
        assert_eq!(
            link_target("/etc/hosts", None).as_deref(),
            Some("/etc/hosts")
        );
        assert_eq!(
            link_target("/tmp/my%20file.md#top", None).as_deref(),
            Some("/tmp/my file.md")
        );
        // An encoded leading `/` makes the path absolute, as a typed one does.
        assert_eq!(
            link_target("%2Fetc%2Fhosts", Some(Path::new("/d"))).as_deref(),
            Some("/etc/hosts")
        );
        // A single-letter "scheme" is a Windows drive, treated as a relative path here.
        assert_eq!(
            link_target("C:notes.md", Some(Path::new("/d"))).as_deref(),
            Some("/d/C:notes.md")
        );
        assert_eq!(
            link_target("1x:y", Some(Path::new("/d"))).as_deref(),
            Some("/d/1x:y")
        );
        assert_eq!(
            link_target("a_b:c", Some(Path::new("/d"))).as_deref(),
            Some("/d/a_b:c")
        );
    }

    /// Windows paths: drive letters and UNC shares are absolute, `/` starts a
    /// path on the base's drive, and the target uses `\` throughout. Only
    /// true on Windows.
    #[cfg(windows)]
    #[test]
    fn absolute_paths_and_drive_letters() {
        let base = Some(Path::new(r"C:\docs"));
        for (link, expected) in [
            ("guide/intro.md#setup", r"C:\docs\guide\intro.md"),
            (r"guide\intro.md", r"C:\docs\guide\intro.md"),
            ("../other/notes.md", r"C:\docs\..\other\notes.md"),
            ("/top/x.md", r"C:\top\x.md"),
            ("D:/x/y.md", r"D:\x\y.md"),
            (r"D:\x\y.md", r"D:\x\y.md"),
            ("//server/share/x.md", r"\\server\share\x.md"),
            ("1x:y", r"C:\docs\1x:y"),
            ("my%20notes/a%2Fb.md#x", r"C:\docs\my notes\a\b.md"),
            ("sub%5Cx.md", r"C:\docs\sub\x.md"),
            ("D:/my%20docs/x.md", r"D:\my docs\x.md"),
            ("%2Ftop/x.md", r"C:\top\x.md"),
        ] {
            assert_eq!(link_target(link, base).as_deref(), Some(expected), "{link}");
        }
        assert_eq!(
            link_target("D:/x/y.md", None).as_deref(),
            Some(r"D:\x\y.md")
        );
        // A verbatim base, where `/` is not a separator.
        assert_eq!(
            link_target("a/b.md", Some(Path::new(r"\\?\C:\docs"))).as_deref(),
            Some(r"\\?\C:\docs\a\b.md")
        );
    }

    #[test]
    fn plain_text_covers_every_item_kind() {
        let items = items(
            "1. one\n2. two\n\n![alt text](x.png)\n\n```\ncode\n```\n\n| h |\n|---|\n| c |\n",
        );
        assert_eq!(plain_text(&items), "one\ntwo\nalt text\ncode\nh");
    }
}
