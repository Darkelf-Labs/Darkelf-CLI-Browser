# Native port baseline

Original repository commit: f0b7d4909f0cb2524ce34c98e069bc67b1ef04e9.
Original cli.py Git blob: f9db6bf03eed3dda0605aade13a6996f2184ed5d.
The owner's supplied cli.py matches the repository Git blob.

| Original behavior | Rust implementation |
|---|---|
| main_menu / run_browser_mode | main.rs, same menu text and --browser |
| Page.fetch | browser.rs Page parser, numbered results and dividers |
| DarkelfCLIBrowser.render / render_footer | native rounded panels and shortcut footer |
| DARKELF_THEMES | original ANSI color roles and standard SGR sequences, blue default, t menu |
| open_link / history / tabs | Browser navigation and tab state |
| do_search / next_match / headings | Browser page find and heading jump |
| render_markdown / export_links | native formatted text and opt-in file export |
| repl_main | original commands and prompt, additional links command |
| fetch_with_requests / fallback_search | reqwest, TLS verification, bounded requests |
| Ordinary requests.Session networking | Direct HTTPS with reqwest; no bundled Tor |

The original Python had unused legacy helpers and a subprocess curl path.
Those are deliberately not reintroduced. Rich's exact text rendering and
all external provider responses are not guaranteed to match byte-for-byte;
native console output depends on terminal width and ANSI color settings.
Normal runtime is Rust. Python remains only as a build-time dependency notice tool and in CI.
Maturin packages the standalone Rust executable.
