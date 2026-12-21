# Darkelf CLI  [![PyPI Downloads](https://static.pepy.tech/personalized-badge/darkelf-cli?period=total&units=INTERNATIONAL_SYSTEM&left_color=BLACK&right_color=GREEN&left_text=downloads)](https://pepy.tech/projects/darkelf-cli)

> A privacy-focused command-line web browser for the terminal.

Darkelf CLI is a lightweight terminal web browser written in native Rust that provides a fast, keyboard-driven browsing experience. It features DuckDuckGo search, multiple browsing modes, page rendering, tab management, history, Markdown rendering, customizable themes, and privacy-oriented networking features—all without requiring a graphical interface.

---

## Features

* 🌐 Terminal-based web browser
* 🔍 DuckDuckGo HTML search
* 🔗 Open HTTP or HTTPS pages (standard ports, unsafe local destinations blocked)
* 📄 Readable page rendering
* 🔖 Link extraction and navigation
* 📚 Browsing history
* 📑 Multi-tab browsing
* 🎨 Multiple built-in themes
* 🔎 Search within pages
* 📝 Markdown page rendering
* 📤 Export links to text files
* 📂 Heading navigation
* 🛡️ Stealth request mode
* 🔒 Session isolation
* 🎲 Randomized request headers
* 🚫 Basic tracker detection
* ⚡ Lightweight with minimal dependencies

---

# Installation

Install from PyPI:

```bash
pipx install darkelf-cli
```
---

# Quick Start

Launch Darkelf CLI:

```bash
darkelf-cli
```

Start directly in browser mode:

```bash
darkelf-cli --browser
```

Display help:

```bash
darkelf-cli --help
```

---

# Browser Controls

| Key   | Action                  |
| ----- | ----------------------- |
| ↑ / ↓ | Scroll page             |
| W / S | Scroll page             |
| J / K | Vim-style scrolling     |
| O     | Open link               |
| U     | Open URL                |
| B     | Back                    |
| H     | View history            |
| T     | Manage tabs             |
| t     | Change theme            |
| F     | Search DuckDuckGo       |
| /     | Search within page      |
| N     | Next search match       |
| G     | Jump to heading         |
| M     | Render page as Markdown |
| L     | List links              |
| E     | Export links            |
| ?     | Help                    |
| Q     | Quit                    |

---

# CLI Mode

Commands:

```text
search <query>
open <url>
debug <query>
stealth
help
exit
```

Example:

```text
darkelf> search python requests
darkelf> open https://python.org
```

---

# Themes

Darkelf CLI includes several built-in themes.

* Blue
* Dark
* Hacker
* Light

Themes can be changed at runtime while browsing. Blue is the original default. The original Rich ANSI color roles are ported to Rust; terminal palette settings control their displayed colors.

---

# Privacy Features

Darkelf CLI includes several privacy-oriented capabilities designed to reduce unnecessary information leakage during normal browsing.

* Randomized User-Agent headers
* Explicit Accept-Language for text browsing
* Configurable request delays
* Session isolation
* Optional stealth mode
* Tracker detection and blocking
* Minimal logging outside debug mode

These features minimize some exposure; they do not guarantee anonymity or fingerprint resistance.

---

# Networking

Ordinary HTTP(S) networking is used by default, as in the original Python
CLI. No bundled proxy or Tor process is required. External websites can
see your IP address even when stealth request mode is enabled.

```bash
darkelf-cli --check-search
darkelf-cli --browser
```

DuckDuckGo HTML/Lite and Brave fallback search providers may reject requests.
Challenges are reported clearly rather than bypassed. HTTP redirects and
response sizes are bounded; TLS certificates are validated. Onion addresses
are unsupported. No JavaScript or page subresources are executed.

## Compare themes offline

```bash
darkelf-cli --preview-interface --theme blue
darkelf-cli --preview-interface --theme dark
darkelf-cli --preview-interface --theme hacker
darkelf-cli --preview-interface --theme light
```

# Requirements

Python 3.11+ is needed for pipx packaging, not for the native executable.
Rust is needed to build from source.

# Project Layout

```text
darkelf-cli/
├── Cargo.toml
├── Cargo.lock
├── src/
│   ├── main.rs
│   └── browser.rs
├── tools/
├── pyproject.toml
├── README.md
├── RELEASE_NOTES.md
├── PORTING.md
└── LICENSE
```

Maturin packages the native Rust executable. The build-only Python helper
collects dependency license notices. No Python browser, requests, BeautifulSoup or Rich
runtime remains. Markdown is rendered as native formatted text, not a complete
Rich renderer.

```bash
cargo fmt --all
cargo test --locked --all-targets
cargo clippy --locked --all-targets -- -D warnings
cargo audit --deny warnings
cargo metadata --locked --format-version 1 | python3 tools/collect-rust-notices.py
cargo build --release --locked
```

GitHub Actions builds the five supported native wheels plus the source
distribution, tests the installed wheel executable, and publishes via
the existing PyPI Trusted Publisher workflow after a release tag. Validate
the live browser and all four themes locally before pushing a tag.

---

# License

Licensed under the **GNU Lesser General Public License v3.0 (LGPL-3.0-or-later)**.

See the LICENSE file for complete licensing information.

---

# Disclaimer

Darkelf CLI is provided for educational, research, privacy, and legitimate Open Source Intelligence (OSINT) purposes.

Users are solely responsible for ensuring that their use of this software complies with applicable laws, regulations, export controls, and the terms of service of any websites or services they access.

---

# Contributing

Contributions are welcome.

Bug reports, feature requests, documentation improvements, and pull requests are appreciated.

If submitting a bug report, please include:

* Operating system
* Python version
* Darkelf CLI version
* Steps to reproduce
* Expected behavior
* Actual behavior

---

# Roadmap

Future development may include:

* Bookmark management
* Download manager
* Cookie management
* Reader mode
* Additional search engines
* Plugin architecture
* Configuration file support
* Improved HTML rendering
* Accessibility enhancements
* Performance optimizations

---

# Author

**Dr. Kevin Moore**

---

## Support

If you find Darkelf CLI useful:

* ⭐ Star the repository
* 🐞 Report bugs
* 💡 Suggest new features
* 🤝 Contribute improvements

---

**Darkelf CLI** — A fast, privacy-focused browser built for the terminal.
