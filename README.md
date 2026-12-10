# rel

rel is a coding agent that you can use to improve rel. Ask it to change its own source, and when you're happy with the change, rebuild. rel builds the new version and relaunches into it, and your Session picks up where it left off.

![The rel desktop app, with a list of Sessions on the left and a Session View on the right](docs/images/gui.png)

## What it does

- **Two interfaces.** The desktop GUI lets you tile Sessions side by side. The TUI runs full-screen in a terminal. Both work on the same Sessions.
- **Sessions that last.** Every conversation is saved as it happens, and you can come back to any of them later. Each new Session gets its own git worktree, so several can work at once without getting in each other's way.
- **Your choice of model.** rel talks to Claude, OpenAI and DeepSeek out of the box. You can switch a Session to a different model between Turns.
- **A sandbox for shell commands.** The agent's commands run in a container with no network access. They can see your project but not your `.git` directory or `.env` file, so the agent can build and test without stopping to ask you each time.
- **Web access you approve.** The agent can search the web and read pages, and it asks before fetching from a site you haven't approved.
- **Skills you already have.** rel reads Skills from `.agents/skills`, the same directories other agent tools use. Type `/` and a Skill's name to run it.
- **Real Vim in the prompt.** If you have Neovim installed, you type into an actual `nvim`, with your own config.

## Getting started

rel runs on macOS. Linux is supported but not yet tested.

You'll need:

- Rust. The repository pins the toolchain, so `rustup` installs the right one on first build.
- Podman, or Docker, Finch or nerdctl, for the sandbox.
- Neovim, if you want Vim input.
- An API key for at least one model provider.

Put your key in an environment variable, your system keychain, or a `.env` file in your project:

```sh
export ANTHROPIC_API_KEY=...
```

The other built-in providers read `OPENAI_API_KEY` and `DEEPSEEK_API_KEY`. Web search reads `JINA_API_KEY`.

Then, from a clone of this repository:

```sh
cargo run -p rel-gui   # the desktop app
cargo run -p rel-cli   # the terminal interface
```

### Running from the terminal

```sh
rel                          # open the TUI
rel --resume                 # pick up your newest Session
rel --scratch                # a Session with web access but no project, for quick questions
rel -p "summarize the diff"  # run one prompt and exit
rel --connection openai      # use a different provider
```

## Settings

Settings live in `config.toml`, under `~/Library/Application Support/rel/` on macOS and `~/.config/rel/` on Linux. Without one, rel uses Claude. To add your own provider or model:

```toml
default_connection = "work"
default_model = "claude-sonnet-5-5"

[connections.work]
provider = "anthropic"
secret = "WORK_ANTHROPIC_KEY"
effort = "low"

[connections.local]
provider = "openai"
secret = "LOCAL_KEY"
base_url = "http://localhost:8080/"
model = "my-model"
```

`secret` is the name of the variable that holds the key, not the key itself.

## License

MIT. See [LICENSE.md](LICENSE.md).
