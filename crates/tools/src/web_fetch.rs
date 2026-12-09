/// Which addresses a fetch may connect to.
mod address;
/// Turning a fetched page into text the model can read.
mod page;

use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use reqwest::header::{CONTENT_TYPE, LOCATION};
use reqwest::{Client, Response, StatusCode, Url, redirect};
use serde::Deserialize;
use serde_json::{Value, json};

use super::parse_input;
use address::{Reach, Resolver};
use page::Page;
use sstack::connection::ToolSpec;
use sstack::tools::{FetchRequest, HostApprover, HostVerdict, Tool, ToolError};

/// The most characters of a page returned by one call. The model asks for the rest with
/// `offset`.
const MAX_CHARS: usize = 20_000;

/// The largest page fetched, in bytes, before it is turned into text.
const MAX_BYTES: usize = 5 * 1024 * 1024;

/// The most redirects followed from one URL.
const MAX_REDIRECTS: usize = 10;

/// How long a fetch may take, from connecting to the last byte.
const TIMEOUT: Duration = Duration::from_secs(30);

/// What fetches call themselves. Some servers, GitHub's API among them, refuse a request that
/// names nothing.
const USER_AGENT: &str = concat!("sstack/", env!("CARGO_PKG_VERSION"));

/// The most characters of an error reply's body shown with its status.
const MAX_ERROR_CHARS: usize = 2_000;

/// The tool that reads one web page as text, from hosts the person approved.
///
/// It runs on the host, outside the Sandbox, so it connects only to public addresses, and it
/// asks about every host it reaches, the first URL's and every redirect's.
pub(super) struct WebFetch {
    /// Who decides which hosts the model may fetch from.
    approver: Arc<dyn HostApprover>,
    /// Which addresses fetches may connect to.
    reach: Reach,
    /// The connection pool every fetch shares, which follows no redirect by itself.
    client: Client,
}

impl WebFetch {
    /// Creates the tool, asking `approver` about each host before fetching from it.
    pub(super) fn new(approver: Arc<dyn HostApprover>) -> Self {
        Self::reaching(approver, Reach::Public)
    }

    /// Creates the tool connecting only to addresses `reach` allows.
    fn reaching(approver: Arc<dyn HostApprover>, reach: Reach) -> Self {
        let client = Client::builder()
            .redirect(redirect::Policy::none())
            .dns_resolver(Arc::new(Resolver(reach)))
            // A proxy would look names up itself, out of the resolver's sight.
            .no_proxy()
            .timeout(TIMEOUT)
            .user_agent(USER_AGENT)
            .build()
            .unwrap_or_default();
        Self {
            approver,
            reach,
            client,
        }
    }

    /// Fetches `url`, following redirects, and returns the page it ends on.
    ///
    /// # Errors
    /// Fails when a host is out of reach or not approved, or the fetch fails.
    async fn follow(&self, mut url: Url) -> Result<Page, ToolError> {
        for _ in 0..=MAX_REDIRECTS {
            self.reach.check(&url).await.map_err(ToolError::Failed)?;
            self.approve(&url).await?;
            let response = self.client.get(url.clone()).send().await;
            let response = response.map_err(|error| failure(&url, &error))?;
            match redirect_target(&url, &response)? {
                Some(next) => url = next,
                None => return read_page(url, response).await,
            }
        }
        let error = format!("{url} redirected more than {MAX_REDIRECTS} times");
        Err(ToolError::Failed(error))
    }

    /// Asks whether the model may fetch `url`.
    ///
    /// # Errors
    /// Fails when the person did not allow its host, or put the question off.
    async fn approve(&self, url: &Url) -> Result<(), ToolError> {
        let host = url.host_str().unwrap_or_default().to_owned();
        let request = FetchRequest {
            url: url.to_string(),
            host,
        };
        match self.approver.approve_host(&request).await {
            HostVerdict::Allow => Ok(()),
            HostVerdict::Defer => Err(ToolError::Deferred),
            HostVerdict::Deny => Err(ToolError::Failed(format!(
                "the person did not allow fetching from {}",
                request.host
            ))),
        }
    }
}

/// Reads the page `response` is bringing from `url`.
///
/// # Errors
/// Fails when the server answered with an error, saying what its reply said, or when the page is
/// larger than [`MAX_BYTES`] or the connection broke.
async fn read_page(url: Url, mut response: Response) -> Result<Page, ToolError> {
    let status = response.status();
    let content_type = response.headers().get(CONTENT_TYPE);
    let content_type = content_type.and_then(|value| value.to_str().ok());
    let content_type = content_type.map(str::to_owned);
    let mut body = vec![];
    while let Some(chunk) = response.chunk().await.map_err(|e| failure(&url, &e))? {
        body.extend_from_slice(&chunk);
        if body.len() > MAX_BYTES {
            let error = format!("{url} is larger than {MAX_BYTES} bytes");
            return Err(ToolError::Failed(error));
        }
    }
    let page = Page {
        url,
        content_type,
        body,
    };
    if status.is_success() {
        return Ok(page);
    }
    Err(ToolError::Failed(refusal(&page, status)))
}

/// Says that the server sending `page` answered with the error `status`, followed by the start of
/// what the page says, since servers often explain the error there.
fn refusal(page: &Page, status: StatusCode) -> String {
    let said = page.text(false).unwrap_or_default();
    let said: String = said.chars().take(MAX_ERROR_CHARS).collect();
    if said.is_empty() {
        return format!("{} answered {status}", page.url);
    }
    format!("{} answered {status}:\n\n{said}", page.url)
}

/// Returns why fetching `url` failed, with every cause `error` carries, since the useful one,
/// such as an address out of reach, is often deep inside.
fn failure(url: &Url, error: &reqwest::Error) -> ToolError {
    let mut message = format!("could not fetch {url}");
    let mut cause: Option<&dyn std::error::Error> = Some(error);
    while let Some(current) = cause {
        message.push_str(": ");
        message.push_str(&current.to_string());
        cause = current.source();
    }
    ToolError::Failed(message)
}

/// Returns where `response`, fetched from `url`, redirects to, if it is a redirect.
///
/// # Errors
/// Fails when the redirect leads nowhere a fetch may go.
fn redirect_target(url: &Url, response: &Response) -> Result<Option<Url>, ToolError> {
    if !response.status().is_redirection() {
        return Ok(None);
    }
    let location = response.headers().get(LOCATION);
    let location = location.and_then(|value| value.to_str().ok());
    let Some(location) = location else {
        return Ok(None);
    };
    let next = url.join(location);
    let next =
        next.map_err(|error| ToolError::Failed(format!("{url} redirected badly: {error}")))?;
    web_url(next.as_str()).map(Some)
}

/// Parses `text` as a URL a fetch may go to.
///
/// # Errors
/// Fails when `text` is not a URL, or not an `http` or `https` one.
fn web_url(text: &str) -> Result<Url, ToolError> {
    let url = Url::parse(text);
    let url = url.map_err(|error| ToolError::Failed(format!("{text} is not a URL: {error}")))?;
    match url.scheme() {
        "http" | "https" => Ok(url),
        _ => Err(ToolError::Failed(format!(
            "web_fetch reads only http and https URLs, not {text}"
        ))),
    }
}

/// Returns the part of `text` starting `offset` characters in, at most [`MAX_CHARS`] long, saying
/// where the next part starts if there is more.
///
/// # Errors
/// Fails when `offset` is past the end of `text`.
fn window(text: &str, offset: usize) -> Result<String, ToolError> {
    let total = text.chars().count();
    if offset > 0 && offset >= total {
        return Err(ToolError::Failed(format!(
            "offset {offset} is past the end of the page, which has {total} characters"
        )));
    }
    let part: String = text.chars().skip(offset).take(MAX_CHARS).collect();
    let end = offset + part.chars().count();
    if end == total {
        return Ok(part);
    }
    Ok(format!(
        "{part}\n\n[characters {offset} to {end} of {total}: call again with offset {end} for \
         more]"
    ))
}

/// The input to the `web_fetch` tool.
#[derive(Deserialize)]
struct WebFetchInput {
    /// The page to read.
    url: String,
    /// How many characters into the page's text to start.
    #[serde(default)]
    offset: usize,
    /// Whether to keep the whole of an HTML page, rather than only its article.
    #[serde(default)]
    raw: bool,
}

#[async_trait]
impl Tool for WebFetch {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: "web_fetch".into(),
            description: format!(
                "Read one web page as text: HTML as Markdown, other text as it is. The first \
                 fetch from each host asks the person. Returns at most {MAX_CHARS} characters, \
                 and says which offset to pass for the rest."
            ),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "url": {"type": "string", "description": "The http or https URL to read"},
                    "offset": {
                        "type": "integer",
                        "description": "How many characters into the page to start"
                    },
                    "raw": {
                        "type": "boolean",
                        "description": "Keep the whole HTML page, navigation included, \
                                        instead of only its main content"
                    }
                },
                "required": ["url"]
            }),
        }
    }

    async fn run(&self, input: Value) -> Result<String, ToolError> {
        let input: WebFetchInput = parse_input(input)?;
        let requested = web_url(&input.url)?;
        let page = self.follow(requested.clone()).await?;
        let text = page.text(input.raw).map_err(ToolError::Failed)?;
        let part = window(&text, input.offset)?;
        // The model needs the page's own URL to follow its relative links.
        if page.url == requested {
            return Ok(part);
        }
        Ok(format!("[fetched from {}]\n\n{part}", page.url))
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::sync::Mutex;

    use serde_json::json;
    use sstack::tools::{FetchRequest, HostVerdict};
    use wiremock::matchers::{header, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use super::*;

    /// A [`HostApprover`] that answers from a fixed list, allowing any host not on it, and
    /// remembers every request.
    #[derive(Default)]
    struct Fake {
        /// The answer for each host that is not simply allowed.
        answers: HashMap<String, HostVerdict>,
        /// The requests made, in order.
        asked: Mutex<Vec<FetchRequest>>,
    }

    #[async_trait]
    impl HostApprover for Fake {
        async fn approve_host(&self, request: &FetchRequest) -> HostVerdict {
            self.asked.lock().unwrap().push(request.clone());
            let answer = self.answers.get(&request.host);
            answer.copied().unwrap_or(HostVerdict::Allow)
        }
    }

    /// Returns the tool asking `approver`, able to reach servers that tests run.
    fn tool(approver: Arc<Fake>) -> WebFetch {
        WebFetch::reaching(approver, Reach::PublicAndLoopback)
    }

    /// Starts a server answering `GET /page` with `body` of `content_type`.
    async fn serving(content_type: &str, body: impl Into<Vec<u8>>) -> MockServer {
        let server = MockServer::start().await;
        let response = ResponseTemplate::new(200).set_body_raw(body.into(), content_type);
        Mock::given(method("GET"))
            .and(path("/page"))
            .respond_with(response)
            .mount(&server)
            .await;
        server
    }

    /// A page whose article sits among navigation, a footer and a script.
    const ARTICLE: &str = r#"<!doctype html>
<html><head><title>Converting HTML</title><script>track()</script></head>
<body>
<nav><a href="/">Home</a> | <a href="/blog">Blog</a> | <a href="/about">About us</a></nav>
<article>
<h1>Converting HTML</h1>
<p>htmd turns HTML into Markdown. It follows turndown.js closely, and it passes every one of
turndown's own test cases, which makes it a safe choice for pages of any shape.</p>
<p>Tables come out as Markdown tables, and code blocks keep their language, so the result reads
well in a terminal and in a model's context alike. This paragraph is long enough to count.</p>
<p>A third paragraph adds more prose, because Readability looks for a body of text before it
believes it has found the article rather than a menu or a list of links to elsewhere.</p>
</article>
<footer>Copyright 2026, all rights reserved. Subscribe to our newsletter.</footer>
</body></html>"#;

    #[tokio::test]
    async fn reads_an_html_page_as_markdown_keeping_only_its_article() {
        let server = serving("text/html; charset=utf-8", ARTICLE).await;
        let tool = tool(Arc::default());

        let url = format!("{}/page", server.uri());
        let output = tool.run(json!({"url": url})).await.unwrap();

        assert!(
            output.contains("htmd turns HTML into Markdown."),
            "{output}"
        );
        assert!(!output.contains("About us"), "{output}");
        assert!(!output.contains("newsletter"), "{output}");
        assert!(!output.contains("track()"), "{output}");
        assert!(!output.contains("<p>"), "{output}");
    }

    #[tokio::test]
    async fn a_raw_fetch_keeps_the_whole_page_without_its_scripts() {
        let server = serving("text/html", ARTICLE).await;
        let tool = tool(Arc::default());

        let url = format!("{}/page", server.uri());
        let output = tool.run(json!({"url": url, "raw": true})).await.unwrap();

        assert!(output.contains("About us"), "{output}");
        assert!(output.contains("newsletter"), "{output}");
        assert!(!output.contains("track()"), "{output}");
    }

    #[tokio::test]
    async fn a_page_with_no_article_is_converted_whole() {
        let server = serving("text/html", "<ul><li><a href='/a'>A</a></li></ul>").await;
        let tool = tool(Arc::default());

        let url = format!("{}/page", server.uri());
        let output = tool.run(json!({"url": url})).await.unwrap();

        assert_eq!(output, "- [A](/a)");
    }

    #[tokio::test]
    async fn text_comes_back_as_it_is() {
        let json = r#"{"name": "htmd", "<b>": true}"#;
        for content_type in ["application/json", "text/plain", "text/x-rust"] {
            let server = serving(content_type, json).await;
            let url = format!("{}/page", server.uri());

            let output = tool(Arc::default()).run(json!({"url": url})).await;

            assert_eq!(output, Ok(json.to_owned()), "{content_type}");
        }
    }

    #[tokio::test]
    async fn binary_pages_are_refused() {
        let server = serving("image/png", [0x89, b'P', b'N', b'G']).await;
        let tool = tool(Arc::default());

        let url = format!("{}/page", server.uri());
        let output = tool.run(json!({"url": url})).await;

        let expected = "web_fetch reads only text and HTML, and this page is image/png";
        assert_eq!(output, Err(ToolError::Failed(expected.into())));
    }

    #[tokio::test]
    async fn a_long_page_comes_in_parts_that_say_where_the_next_begins() {
        let text = "a".repeat(MAX_CHARS) + &"b".repeat(10);
        let server = serving("text/plain", text).await;
        let tool = tool(Arc::default());
        let url = format!("{}/page", server.uri());

        let first = tool.run(json!({"url": url})).await.unwrap();
        let rest = tool.run(json!({"url": url, "offset": MAX_CHARS})).await;

        let total = MAX_CHARS + 10;
        let more = format!(
            "\n\n[characters 0 to {MAX_CHARS} of {total}: call again with offset {MAX_CHARS} \
             for more]"
        );
        assert_eq!(first, "a".repeat(MAX_CHARS) + &more);
        assert_eq!(rest, Ok("b".repeat(10)));
    }

    #[tokio::test]
    async fn an_offset_past_the_end_is_refused() {
        let server = serving("text/plain", "short").await;
        let url = format!("{}/page", server.uri());

        let output = tool(Arc::default())
            .run(json!({"url": url, "offset": 5}))
            .await;

        let expected = "offset 5 is past the end of the page, which has 5 characters";
        assert_eq!(output, Err(ToolError::Failed(expected.into())));
    }

    #[tokio::test]
    async fn asks_about_the_host_with_the_whole_url() {
        let server = serving("text/plain", "hi").await;
        let approver = Arc::new(Fake::default());

        let url = format!("{}/page?q=secret", server.uri());
        tool(approver.clone())
            .run(json!({"url": url}))
            .await
            .unwrap();

        let expected = FetchRequest {
            url,
            host: "127.0.0.1".into(),
        };
        assert_eq!(*approver.asked.lock().unwrap(), [expected]);
    }

    #[tokio::test]
    async fn a_denied_or_put_off_host_is_never_fetched() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .respond_with(ResponseTemplate::new(200))
            .expect(0)
            .mount(&server)
            .await;
        let url = format!("{}/page", server.uri());
        let answering = |verdict| {
            let answers = HashMap::from([("127.0.0.1".to_owned(), verdict)]);
            tool(Arc::new(Fake {
                answers,
                ..Fake::default()
            }))
        };

        let denied = answering(HostVerdict::Deny).run(json!({"url": url})).await;
        let put_off = answering(HostVerdict::Defer).run(json!({"url": url})).await;

        let expected = "the person did not allow fetching from 127.0.0.1";
        assert_eq!(denied, Err(ToolError::Failed(expected.into())));
        assert_eq!(put_off, Err(ToolError::Deferred));
    }

    #[tokio::test]
    async fn a_redirect_asks_about_the_host_it_leads_to() {
        let target = serving("text/plain", "landed").await;
        let start = MockServer::start().await;
        // `localhost` is a different host from `127.0.0.1`, though it is the same machine.
        let location = format!("{}/page", target.uri()).replace("127.0.0.1", "localhost");
        Mock::given(path("/go"))
            .respond_with(ResponseTemplate::new(302).insert_header("Location", location.as_str()))
            .mount(&start)
            .await;
        let approver = Arc::new(Fake {
            answers: HashMap::from([("localhost".to_owned(), HostVerdict::Deny)]),
            ..Fake::default()
        });

        let url = format!("{}/go", start.uri());
        let output = tool(approver.clone()).run(json!({"url": url})).await;

        let hosts: Vec<_> = (approver.asked.lock().unwrap().iter())
            .map(|request| request.host.clone())
            .collect();
        assert_eq!(hosts, ["127.0.0.1", "localhost"]);
        let expected = "the person did not allow fetching from localhost";
        assert_eq!(output, Err(ToolError::Failed(expected.into())));
    }

    #[tokio::test]
    async fn a_redirected_fetch_says_where_it_ended() {
        let server = serving("text/plain", "landed").await;
        let page = format!("{}/page", server.uri());
        Mock::given(path("/go"))
            .respond_with(ResponseTemplate::new(301).insert_header("Location", "/page"))
            .mount(&server)
            .await;

        let url = format!("{}/go", server.uri());
        let output = tool(Arc::default()).run(json!({"url": url})).await;

        assert_eq!(output, Ok(format!("[fetched from {page}]\n\nlanded")));
    }

    #[tokio::test]
    async fn an_error_reply_includes_what_the_server_said() {
        let server = MockServer::start().await;
        let said = r#"{"message": "Request forbidden by administrative rules."}"#;
        Mock::given(path("/said"))
            .respond_with(ResponseTemplate::new(403).set_body_raw(said, "application/json"))
            .mount(&server)
            .await;
        Mock::given(path("/silent"))
            .respond_with(ResponseTemplate::new(404))
            .mount(&server)
            .await;
        let tool = tool(Arc::default());

        let (forbidden, missing) = (
            format!("{}/said", server.uri()),
            format!("{}/silent", server.uri()),
        );
        let forbidden_output = tool.run(json!({"url": forbidden})).await;
        let missing_output = tool.run(json!({"url": missing})).await;

        let expected = format!("{forbidden} answered 403 Forbidden:\n\n{said}");
        assert_eq!(forbidden_output, Err(ToolError::Failed(expected)));
        let expected = format!("{missing} answered 404 Not Found");
        assert_eq!(missing_output, Err(ToolError::Failed(expected)));
    }

    #[tokio::test]
    async fn names_itself_to_the_server() {
        let server = MockServer::start().await;
        Mock::given(header("user-agent", USER_AGENT))
            .respond_with(ResponseTemplate::new(200).set_body_raw("hi", "text/plain"))
            .mount(&server)
            .await;

        let url = format!("{}/page", server.uri());
        let output = tool(Arc::default()).run(json!({"url": url})).await;

        assert_eq!(output, Ok("hi".to_owned()));
    }

    #[tokio::test]
    async fn local_addresses_are_refused_without_asking() {
        let server = serving("text/plain", "private").await;
        let port = server.address().port();
        let approver = Arc::new(Fake::default());
        let tool = WebFetch::new(approver.clone());

        for url in [
            format!("http://127.0.0.1:{port}/page"),
            format!("http://[::1]:{port}/page"),
            format!("http://localhost:{port}/page"),
            "http://printer.local/".to_owned(),
        ] {
            let output = tool.run(json!({"url": url})).await;
            let Err(ToolError::Failed(message)) = output else {
                panic!("{url} gave {output:?}");
            };
            assert!(
                message.contains("local or private address"),
                "{url}: {message}"
            );
        }
        assert!(approver.asked.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn only_web_urls_are_fetched() {
        let tool = tool(Arc::default());

        let file = tool.run(json!({"url": "file:///etc/passwd"})).await;
        let nonsense = tool.run(json!({"url": "not a url"})).await;

        let expected = "web_fetch reads only http and https URLs, not file:///etc/passwd";
        assert_eq!(file, Err(ToolError::Failed(expected.into())));
        assert!(nonsense.is_err());
    }
}
