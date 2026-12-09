# Web access is our own tools, approved per host

The model reaches the web through two tools of our own in `sstack-tools`: `web_search`, which asks a Search Service for results, and `web_fetch`, which downloads one page. We rejected the search that Anthropic and OpenAI run on their own servers. DeepSeek has none, and its results come back as Provider Payload that no other Provider can read, so a Session that moved to another Connection would carry search results its new Provider could not use (ADR 0002).

Both tools run in the Running Harness on the host, so they give the model the network that the Sandbox withholds. A search query goes only to the Search Service the person chose, so `web_search` runs without asking. A fetched URL can go anywhere and can carry anything the model has read, so `web_fetch` asks the first time it reaches each host. Hosts that a search returned and URLs the person typed ask too. The person approves an Approved Host for the Session or for every Session in the project. Project approvals live in the person's own config and never in the repository, because a repository that approved its own hosts would let whoever wrote it receive data without anyone being asked. A redirect to a host not yet approved asks in the same way. `web_fetch` refuses local and private addresses, and it checks the address a name resolves to as well as the name.

The Search Service returns snippets only. A service that fetched whole pages for us would let the model read hosts nobody approved.

## The Search Service seam

`web_search` reaches its Search Service through the `SearchService` trait, which is the seam for replacing the service or adding others. The tool owns everything the model sees, which is its input schema and the layout of the results. An adapter only turns a query into its service's request and turns the response into results. Every adapter shares the same query and result types. We rejected making the trait generic over them, because the tool would then need an input schema for each service, and swapping services would change the tool instead of happening behind it. When only some services support a parameter, it becomes an optional field that the other adapters ignore.

`web_fetch` has no such seam. It always fetches locally, because host approval only means something when the fetch happens where the Harness can check it.

Jina is the only Search Service for now, and nothing chooses between services.

## Why Jina first

Privacy decided it. The person wanted a service that states in writing that it does not train AI models on queries and does not sell or share them, and treated silence or vague terms as a no. In December 2026 no service we checked promised all of no training, no sale and a short retention period by default. Jina came closest. Its terms say it does not use request data to train its models and does not sell personal information. They give no retention period, and since Elastic bought Jina they defer to Elastic's data processing addendum, so they may change.

The other services fell short on the same test:

- Kagi was the first choice, because the person already pays for Kagi Professional. That plan includes no API credits, the API costs $12 per 1,000 searches, and its privacy policy rules out profiling but says nothing about training or sale.
- Perplexity promises not to train on queries, but says retention varies by API and says nothing about sale.
- Brave keeps queries for 90 days, and its terms grant it a sublicensable license to query data.
- Tavily and Exa state that they use queries to improve or train their models.

Jina also costs the least. It charges $50 per billion tokens, and a search costs its 10,000-token minimum, about $0.0005. By default Jina's search fetches the full pages of its top results, which would bypass host approval. The `X-Respond-With: no-content` header returns snippets only. A live request on 2026-12-08 confirmed both the snippets-only output and the price.
