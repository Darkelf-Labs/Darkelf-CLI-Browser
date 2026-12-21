# Darkelf CLI 2.0.0 — Native Rust Edition

Major runtime migration of Darkelf CLI 1.0.5 from Python to Rust.

## What's new

- Native Rust terminal browser and interactive command-line mode.
- Familiar two-mode startup menu, keyboard navigation, themes, history,
  tabs, numbered links, search, page find, heading navigation and export.
- Text-only web rendering, without JavaScript execution.
- Ordinary HTTP(S) networking by default, matching the original CLI.
- Improved bounded HTTP request handling with validated TLS, DuckDuckGo
  HTML/Lite and Brave fallback search. No bundled Tor or proxy startup.
- Original four theme color roles and classic ANSI SGR codes and offline theme previews.
- Native wheels for macOS ARM64 and Intel, Linux ARM64 and x86-64,
  and Windows x86-64.
- Automated CI, linting, Rust dependency audit and installed-wheel executable tests.

## Install or upgrade

```sh
pipx install darkelf-cli
pipx upgrade darkelf-cli
darkelf-cli --check-search
darkelf-cli --browser
```

Python is used for packaging, not the application runtime. Markdown is a
text representation; the browser is not a JavaScript or graphical browser.
Direct networking exposes your IP address, including in stealth mode. Use the software for authorized browsing.

License: LGPL-3.0-or-later. Rust dependencies retain their own licenses.
