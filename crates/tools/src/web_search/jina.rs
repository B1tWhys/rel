//! The Search Service that Jina runs, at `s.jina.ai`.

use async_trait::async_trait;
use reqwest::StatusCode;
use reqwest::header::ACCEPT;
use serde::Deserialize;

use super::{SearchError, SearchQuery, SearchResult, SearchService};

/// The name of the secret holding the API key, looked up like a Connection's secret.
pub(in super::super) const KEY_NAME: &str = "JINA_API_KEY";

/// Where Jina answers searches.
const ENDPOINT: &str = "https://s.jina.ai/";

/// Jina's Search Service, asked for results only, never for the pages they point to.
pub(in super::super) struct Jina {
    /// The connection pool every search shares.
    client: reqwest::Client,
    /// Where searches are sent, which only tests change.
    endpoint: String,
    /// The API key itself, sent with every search.
    key: String,
}

impl Jina {
    /// Creates the service, authenticating every search with the API key `key`.
    pub(in super::super) fn new(key: String) -> Self {
        Self::at(ENDPOINT.to_owned(), key)
    }

    /// Creates the service sending searches to `endpoint` instead of Jina's own.
    fn at(endpoint: String, key: String) -> Self {
        Self {
            client: reqwest::Client::new(),
            endpoint,
            key,
        }
    }
}

/// What Jina answers a search with. Only the fields the results need are read.
#[derive(Deserialize)]
struct Answer {
    /// The results, or nothing when the search failed or found nothing.
    data: Option<Vec<Found>>,
    /// Why the search failed, in Jina's words, when it did.
    #[serde(rename = "readableMessage")]
    readable_message: Option<String>,
}

/// One result as Jina describes it.
#[derive(Deserialize)]
struct Found {
    /// The page's title.
    title: String,
    /// Where the page is.
    url: String,
    /// Jina's snippet of the page. Missing for some results.
    #[serde(default)]
    description: String,
    /// When the page was published, as Jina words it.
    date: Option<String>,
}

impl From<Found> for SearchResult {
    fn from(found: Found) -> Self {
        Self {
            title: found.title,
            url: found.url,
            description: found.description,
            date: found.date,
        }
    }
}

/// Returns the failure for a search Jina answered with `status`, using `answer`'s explanation
/// when it gave one.
fn refusal(status: StatusCode, answer: Option<Answer>) -> SearchError {
    let reason = answer.and_then(|answer| answer.readable_message);
    SearchError(match reason {
        Some(reason) => format!("Jina refused the search ({status}): {reason}"),
        None => format!("Jina refused the search ({status})"),
    })
}

#[async_trait]
impl SearchService for Jina {
    async fn search(&self, query: &SearchQuery) -> Result<Vec<SearchResult>, SearchError> {
        let mut parameters = vec![("q", query.text.as_str())];
        parameters.extend(query.site.as_deref().map(|site| ("site", site)));
        let response = self
            .client
            .get(&self.endpoint)
            .query(&parameters)
            .bearer_auth(&self.key)
            .header(ACCEPT, "application/json")
            // Without this, Jina fetches every result's page, which would let the model read
            // hosts the person never approved.
            .header("X-Respond-With", "no-content")
            .send()
            .await
            .map_err(|error| SearchError(format!("could not reach Jina: {error}")))?;
        let status = response.status();
        let answer = response.json::<Answer>().await;
        match answer {
            Ok(answer) if status.is_success() => {
                let found = answer.data.unwrap_or_default();
                Ok(found.into_iter().map(SearchResult::from).collect())
            }
            answer => Err(refusal(status, answer.ok())),
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use wiremock::matchers::{header, method, query_param, query_param_is_missing};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use super::*;

    /// Returns a search for `text`, within `site` if given.
    fn query(text: &str, site: Option<&str>) -> SearchQuery {
        SearchQuery {
            text: text.into(),
            site: site.map(Into::into),
        }
    }

    /// Returns the service sending searches to `server`, with the key `k`.
    fn jina(server: &MockServer) -> Jina {
        Jina::at(format!("{}/", server.uri()), "k".into())
    }

    #[tokio::test]
    async fn asks_for_results_without_pages_and_reads_them() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(query_param("q", "htmd rust"))
            .and(query_param_is_missing("site"))
            .and(header("Authorization", "Bearer k"))
            .and(header("Accept", "application/json"))
            .and(header("X-Respond-With", "no-content"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "code": 200,
                "data": [
                    {
                        "title": "htmd",
                        "url": "https://crates.io/crates/htmd",
                        "description": "An HTML to Markdown converter.",
                        "date": "Nov 23, 2026",
                        "content": "",
                        "usage": {"tokens": 1112}
                    },
                    {
                        "title": "htmd - Rust",
                        "url": "https://docs.rs/htmd",
                        "description": "API documentation.",
                        "content": ""
                    }
                ],
                "meta": {"usage": {"tokens": 10000}}
            })))
            .expect(1)
            .mount(&server)
            .await;

        let results = jina(&server).search(&query("htmd rust", None)).await;

        let expected = vec![
            SearchResult {
                title: "htmd".into(),
                url: "https://crates.io/crates/htmd".into(),
                description: "An HTML to Markdown converter.".into(),
                date: Some("Nov 23, 2026".into()),
            },
            SearchResult {
                title: "htmd - Rust".into(),
                url: "https://docs.rs/htmd".into(),
                description: "API documentation.".into(),
                date: None,
            },
        ];
        assert_eq!(results, Ok(expected));
    }

    #[tokio::test]
    async fn limits_a_search_to_its_site() {
        let server = MockServer::start().await;
        Mock::given(query_param("site", "docs.rs"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({"data": []})))
            .expect(1)
            .mount(&server)
            .await;

        let results = jina(&server).search(&query("htmd", Some("docs.rs"))).await;

        assert_eq!(results, Ok(vec![]));
    }

    #[tokio::test]
    async fn a_search_with_no_data_found_nothing() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({"data": null})))
            .mount(&server)
            .await;

        let results = jina(&server).search(&query("zzz", None)).await;

        assert_eq!(results, Ok(vec![]));
    }

    #[tokio::test]
    async fn a_refusal_says_why_in_jinas_words() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .respond_with(ResponseTemplate::new(401).set_body_json(json!({
                "data": null,
                "code": 401,
                "readableMessage": "AuthenticationFailedError: Invalid API key"
            })))
            .mount(&server)
            .await;

        let results = jina(&server).search(&query("htmd", None)).await;

        let expected = "Jina refused the search (401 Unauthorized): \
                        AuthenticationFailedError: Invalid API key";
        assert_eq!(results, Err(SearchError(expected.into())));
    }

    #[tokio::test]
    async fn a_failure_without_jinas_words_gives_the_status() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .respond_with(ResponseTemplate::new(502).set_body_string("Bad Gateway"))
            .mount(&server)
            .await;

        let results = jina(&server).search(&query("htmd", None)).await;

        let expected = "Jina refused the search (502 Bad Gateway)";
        assert_eq!(results, Err(SearchError(expected.into())));
    }

    #[tokio::test]
    async fn an_unreachable_service_is_a_failed_search() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        drop(listener);
        let unreachable = Jina::at(format!("http://{address}/"), "k".into());

        let results = unreachable.search(&query("htmd", None)).await;

        let Err(SearchError(message)) = results else {
            panic!("expected a failure, got {results:?}");
        };
        assert!(message.starts_with("could not reach Jina:"), "{message}");
    }
}
