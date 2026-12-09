/// The Search Service that Jina runs.
mod jina;

use async_trait::async_trait;
use serde::Deserialize;
use serde_json::{Value, json};

use super::parse_input;
use sstack::connection::ToolSpec;
use sstack::tools::{Secrets, Tool, ToolError};

/// The tool that searches the web through a Search Service, returning results without the pages
/// themselves, so that reading a page is left to `web_fetch` and its host approval.
pub(super) struct WebSearch {
    /// Where the searches go.
    service: Box<dyn SearchService>,
}

/// The names of the secrets this tool may read, which must be kept from anything the model runs.
pub(super) const SECRET_NAMES: [&str; 1] = [jina::KEY_NAME];

impl WebSearch {
    /// Creates the tool, sending every search to `service`.
    pub(super) fn new(service: Box<dyn SearchService>) -> Self {
        Self { service }
    }

    /// Creates the tool on the Search Service whose key is among `secrets`, or returns nothing
    /// when none is, since the tool could only fail.
    pub(super) fn from_secrets(secrets: &Secrets) -> Option<Self> {
        let key = secrets.get(jina::KEY_NAME)?;
        Some(Self::new(Box::new(jina::Jina::new(key))))
    }
}

/// A Search Service: the seam behind which the service that answers searches can be replaced or
/// joined by others.
///
/// An adapter only translates a [`SearchQuery`] into its service's request and the response into
/// [`SearchResult`]s. What the model sees, its input and the layout of the results, belongs to
/// [`WebSearch`], so every service looks the same to the model.
#[async_trait]
pub(super) trait SearchService: Send + Sync {
    /// Returns what the service finds for `query`, best first, with no pages fetched.
    async fn search(&self, query: &SearchQuery) -> Result<Vec<SearchResult>, SearchError>;
}

/// A search the model asked for, in the same form for every Search Service.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct SearchQuery {
    /// The words to search for.
    pub text: String,
    /// The one site to search within, such as `docs.rs`. Missing searches the whole web. Every
    /// Search Service must honour it, natively or by rewriting the query.
    pub site: Option<String>,
}

/// One page a Search Service found, described without fetching it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct SearchResult {
    /// The page's title.
    pub title: String,
    /// Where the page is.
    pub url: String,
    /// The service's short summary of the page, often a snippet of its text.
    pub description: String,
    /// When the page was published or last changed, as the service words it. Missing when the
    /// service does not know.
    pub date: Option<String>,
}

/// Why a Search Service gave no results, in words the model is shown.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct SearchError(pub String);

/// The input to the `web_search` tool.
#[derive(Deserialize)]
struct WebSearchInput {
    /// What to search for.
    query: String,
    /// The one site to search within.
    site: Option<String>,
}

/// Lays out `results` for the model, numbered from 1, each with its URL on a line of its own.
fn summarize(results: &[SearchResult]) -> String {
    if results.is_empty() {
        return "no results".to_owned();
    }
    let entries = results.iter().enumerate().map(|(index, result)| {
        let heading = format!("{}. {}", index + 1, result.title);
        let details = [
            Some(&result.url),
            result.date.as_ref(),
            Some(&result.description),
        ];
        let details = details
            .into_iter()
            .flatten()
            .map(|line| format!("   {line}"));
        [heading]
            .into_iter()
            .chain(details)
            .collect::<Vec<_>>()
            .join("\n")
    });
    entries.collect::<Vec<_>>().join("\n\n")
}

#[async_trait]
impl Tool for WebSearch {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: "web_search".into(),
            description: "Search the web. Returns the title, URL and a short description of each \
                          result, not the pages themselves: use `web_fetch` to read one."
                .into(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "query": {"type": "string", "description": "What to search for"},
                    "site": {
                        "type": "string",
                        "description": "Only search this site, such as docs.rs"
                    }
                },
                "required": ["query"]
            }),
        }
    }

    async fn run(&self, input: Value) -> Result<String, ToolError> {
        let input: WebSearchInput = parse_input(input)?;
        let query = SearchQuery {
            text: input.query,
            site: input.site,
        };
        let results = self.service.search(&query).await;
        let results = results.map_err(|SearchError(message)| ToolError::Failed(message))?;
        Ok(summarize(&results))
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use super::*;

    /// A Search Service that answers every search with the same results, remembering each query.
    struct Fake {
        /// The answer to every search.
        answer: Result<Vec<SearchResult>, SearchError>,
        /// The queries searched for, in order.
        queries: Arc<Mutex<Vec<SearchQuery>>>,
    }

    #[async_trait]
    impl SearchService for Fake {
        async fn search(&self, query: &SearchQuery) -> Result<Vec<SearchResult>, SearchError> {
            self.queries.lock().unwrap().push(query.clone());
            self.answer.clone()
        }
    }

    /// Returns the tool over a fake service answering `answer`, and the queries it receives.
    fn tool(
        answer: Result<Vec<SearchResult>, SearchError>,
    ) -> (WebSearch, Arc<Mutex<Vec<SearchQuery>>>) {
        let queries = Arc::new(Mutex::new(vec![]));
        let fake = Fake {
            answer,
            queries: queries.clone(),
        };
        (WebSearch::new(Box::new(fake)), queries)
    }

    /// Returns a result for the page at `url`.
    fn result(title: &str, url: &str, date: Option<&str>) -> SearchResult {
        SearchResult {
            title: title.into(),
            url: url.into(),
            description: format!("About {title}."),
            date: date.map(Into::into),
        }
    }

    #[tokio::test]
    async fn lists_each_result_with_its_url_and_any_date() {
        let (tool, _) = tool(Ok(vec![
            result(
                "htmd",
                "https://crates.io/crates/htmd",
                Some("Nov 23, 2026"),
            ),
            result("htmd - Rust", "https://docs.rs/htmd", None),
        ]));

        let output = tool.run(json!({"query": "htmd"})).await.unwrap();

        assert_eq!(
            output,
            "1. htmd\n   https://crates.io/crates/htmd\n   Nov 23, 2026\n   About htmd.\n\n\
             2. htmd - Rust\n   https://docs.rs/htmd\n   About htmd - Rust."
        );
    }

    #[tokio::test]
    async fn passes_the_query_and_site_to_the_search_service() {
        let (tool, queries) = tool(Ok(vec![]));

        tool.run(json!({"query": "html to markdown"}))
            .await
            .unwrap();
        tool.run(json!({"query": "htmd", "site": "docs.rs"}))
            .await
            .unwrap();

        let expected = [
            SearchQuery {
                text: "html to markdown".into(),
                site: None,
            },
            SearchQuery {
                text: "htmd".into(),
                site: Some("docs.rs".into()),
            },
        ];
        assert_eq!(*queries.lock().unwrap(), expected);
    }

    #[tokio::test]
    async fn says_when_nothing_was_found() {
        let (tool, _) = tool(Ok(vec![]));
        let output = tool.run(json!({"query": "zzz"})).await.unwrap();
        assert_eq!(output, "no results");
    }

    #[tokio::test]
    async fn reports_a_failed_search_and_invalid_input_to_the_model() {
        let (tool, _) = tool(Err(SearchError("the key was refused".into())));

        let failed = tool.run(json!({"query": "htmd"})).await;
        let invalid = tool.run(json!({"site": "docs.rs"})).await;

        assert_eq!(failed, Err(ToolError::Failed("the key was refused".into())));
        assert!(invalid.is_err());
    }
}
