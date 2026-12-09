//! Turning a fetched page into text the model can read.

use dom_smoothie::Readability;
use htmd::HtmlToMarkdown;
use htmd::options::{BulletListMarker, CodeBlockStyle, HeadingStyle, Options};
use reqwest::Url;

/// The tags whose contents never reach the model, since they are code or styling, not text.
const SKIPPED_TAGS: [&str; 6] = ["script", "style", "noscript", "template", "svg", "head"];

/// How a page's content type says to read it.
enum Kind {
    /// HTML, converted to Markdown.
    Html,
    /// Text of any kind, such as JSON or source code, read as it is.
    Text,
}

/// A page as it was fetched, before it is turned into text.
pub(super) struct Page {
    /// Where the page was fetched from, after any redirects, against which its relative links
    /// are read.
    pub(super) url: Url,
    /// The page's `Content-Type` header, if it sent one.
    pub(super) content_type: Option<String>,
    /// The page's bytes.
    pub(super) body: Vec<u8>,
}

impl Page {
    /// Returns the page as text: HTML as Markdown, keeping only its article unless `raw` is set
    /// or no article is found, and other text as it is. Bytes that are not UTF-8 become
    /// replacement characters.
    ///
    /// # Errors
    /// Refuses a page that is not text or HTML, such as an image or a PDF.
    pub(super) fn text(&self, raw: bool) -> Result<String, String> {
        let text = String::from_utf8_lossy(&self.body);
        match kind(self.content_type.as_deref())? {
            Kind::Text => Ok(text.into_owned()),
            Kind::Html if raw => Ok(markdown(&text)),
            Kind::Html => Ok(article(&text, &self.url).unwrap_or_else(|| markdown(&text))),
        }
    }
}

/// Returns how to read a page sent with `content_type`. A page with none is taken for text.
///
/// # Errors
/// Names the content type of a page that is neither text nor HTML.
fn kind(content_type: Option<&str>) -> Result<Kind, String> {
    let Some(content_type) = content_type else {
        return Ok(Kind::Text);
    };
    let essence = content_type.split(';').next().unwrap_or_default();
    let essence = essence.trim().to_ascii_lowercase();
    let textual = [
        "application/json",
        "application/xml",
        "application/javascript",
    ];
    let structured = essence.ends_with("+json") || essence.ends_with("+xml");
    match essence.as_str() {
        "text/html" | "application/xhtml+xml" => Ok(Kind::Html),
        _ if essence.starts_with("text/") || structured || textual.contains(&&*essence) => {
            Ok(Kind::Text)
        }
        _ => Err(format!(
            "web_fetch reads only text and HTML, and this page is {essence}"
        )),
    }
}

/// Returns the main content of the HTML page at `url` as Markdown, without its navigation and
/// other surroundings, or nothing when the page does not look like it has one.
fn article(html: &str, url: &Url) -> Option<String> {
    let mut readability = Readability::new(html, Some(url.as_str()), None).ok()?;
    if !readability.is_probably_readable() {
        return None;
    }
    let article = readability.parse().ok()?;
    Some(markdown(&article.content))
}

/// Converts `html` to compact Markdown, leaving out code and styling.
fn markdown(html: &str) -> String {
    let options = Options {
        heading_style: HeadingStyle::Atx,
        code_block_style: CodeBlockStyle::Fenced,
        bullet_list_marker: BulletListMarker::Dash,
        ul_bullet_spacing: 1,
        ol_number_spacing: 1,
        ..Options::default()
    };
    let converter = HtmlToMarkdown::builder()
        .options(options)
        .skip_tags(SKIPPED_TAGS.to_vec())
        .build();
    // Conversion only fails on an I/O error, which a string cannot give.
    let text = converter.convert(html).unwrap_or_default();
    text.trim().to_owned()
}
