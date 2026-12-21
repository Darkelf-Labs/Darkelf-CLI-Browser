// SPDX-License-Identifier: LGPL-3.0-or-later
use anyhow::{Context, Result, bail, ensure};
use crossterm::{
    cursor::MoveTo,
    event::{self, Event, KeyCode, KeyEventKind, KeyModifiers},
    execute,
    style::{Attribute, Color, ResetColor, SetAttribute},
    terminal::{self, Clear, ClearType},
};
use reqwest::{blocking::Client, redirect::Policy};
use scraper::{ElementRef, Html, Selector};
use std::{
    collections::HashSet,
    fs::OpenOptions,
    io::{self, Read, Write},
    net::IpAddr,
    path::PathBuf,
    thread,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use unicode_width::UnicodeWidthChar;
use url::{Host, Url};

const MAX_BODY: usize = 4 * 1024 * 1024;
const MAX_LINKS: usize = 2000;
const MAX_BLOCKS: usize = 3000;
const MAX_TABS: usize = 8;
const MAX_TAB_HISTORY: usize = 12;
const MAX_HISTORY: usize = 100;
const TRACKERS: &[&str] = &[
    "doubleclick.net",
    "google-analytics.com",
    "googletagmanager.com",
    "facebook.net",
    "scorecardresearch.com",
];
const AGENTS: &[&str] = &[
    "Mozilla/5.0 (X11; Linux x86_64; rv:140.0) Gecko/20100101 Firefox/140.0",
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64; rv:140.0) Gecko/20100101 Firefox/140.0",
    "Mozilla/5.0 (Macintosh; Intel Mac OS X 10.15; rv:140.0) Gecko/20100101 Firefox/140.0",
];
const PAGE_SIZE: usize = 15;
const DIVIDER: &str = "════════════════════════════════════════";
const FOOTER: &[&str] = &[
    "[↑/↓/w/s/j/k] Prev/Next Page",
    "[O] Open Link",
    "[U] URL",
    "[B] Back",
    "[H] History",
    "[T] Tabs",
    "[t] Themes",
    "[F] Search",
    "[L] List Links",
    "[E] Export Links",
    "[G] Headings",
    "[M] Markdown",
    "[/] Search",
    "[N] Next match",
    "[?] Help",
    "[Q] Quit",
];
const HELP: &str = "Darkelf CLI Browser Help\n\n[↑/↓/w/s/j/k] : Scroll page up/down\n[O]           : Open link by number\n[U]           : Enter a URL\n[B]           : Go back\n[H]           : Show history\n[T]           : Manage tabs\n[t]           : Change theme\n[F]           : Search DuckDuckGo\n[L]           : List all links on page\n[E]           : Export links to file\n[G]           : Jump to heading\n[M]           : Render page as Markdown\n[/]           : Search within page\n[N]           : Next search match\n[n/N]         : Next/previous match\n[?]           : Show this help\n[Q]           : Quit browser\n\nTips:\nUse [O] to open links, [L] to inspect all links, and [/] to search inside pages.";

fn clean(s: &str) -> String {
    s.chars()
        .filter(|c| !c.is_control() || *c == '\n' || *c == '\t')
        .collect()
}
fn compact(s: &str) -> String {
    clean(s).split_whitespace().collect::<Vec<_>>().join(" ")
}
fn local_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v) => {
            let [a, b, _, _] = v.octets();
            v.is_private()
                || v.is_loopback()
                || v.is_link_local()
                || v.is_unspecified()
                || v.is_multicast()
                || a == 0
                || a >= 224
                || (a == 100 && (64..=127).contains(&b))
        }
        IpAddr::V6(v) => {
            if let Some(ip) = v.to_ipv4_mapped() {
                return local_ip(IpAddr::V4(ip));
            }
            v.is_loopback()
                || v.is_unspecified()
                || v.is_multicast()
                || v.is_unique_local()
                || v.is_unicast_link_local()
        }
    }
}
fn validate(url: &Url) -> Result<()> {
    ensure!(
        matches!(url.scheme(), "http" | "https"),
        "Only HTTP and HTTPS are supported"
    );
    ensure!(
        url.username().is_empty() && url.password().is_none(),
        "URL credentials are blocked"
    );
    ensure!(
        matches!(url.port_or_known_default(), Some(80 | 443)),
        "Only standard HTTP(S) ports are allowed"
    );
    match url.host().context("Missing hostname")? {
        Host::Domain(h) => {
            let h = h.trim_end_matches('.').to_ascii_lowercase();
            ensure!(
                h.contains('.')
                    && ![
                        "localhost",
                        "local",
                        "internal",
                        "lan",
                        "home",
                        "test",
                        "invalid"
                    ]
                    .iter()
                    .any(|x| h == *x || h.ends_with(&format!(".{x}"))),
                "Local hostname blocked"
            );
            ensure!(
                !h.ends_with(".onion"),
                "Onion addresses are not supported by direct networking"
            );
            ensure!(
                !TRACKERS
                    .iter()
                    .any(|x| h == *x || h.ends_with(&format!(".{x}"))),
                "Known tracker blocked"
            );
        }
        Host::Ipv4(v) => ensure!(!local_ip(IpAddr::V4(v)), "Local IP blocked"),
        Host::Ipv6(v) => ensure!(!local_ip(IpAddr::V6(v)), "Local IP blocked"),
    }
    Ok(())
}
fn normal_url(raw: &str) -> Result<Url> {
    let input = raw.trim();
    ensure!(!input.is_empty(), "Empty URL");
    let u = match Url::parse(input) {
        Ok(u) => u,
        Err(_) => Url::parse(&format!("https://{input}"))?,
    };
    validate(&u)?;
    Ok(u)
}
fn resolve(base: &Url, href: &str) -> Result<Url> {
    let mut u = base.join(href)?;
    validate(&u)?;
    if u.host_str()
        .is_some_and(|h| h == "duckduckgo.com" || h.ends_with(".duckduckgo.com"))
        && u.path() == "/l/"
        && let Some((_, target)) = u
            .query_pairs()
            .find(|(k, _)| k == "uddg" || k == "redirect_url")
    {
        u = Url::parse(&target)?;
        validate(&u)?;
    }
    u.set_fragment(None);
    Ok(u)
}
fn search_url(query: &str) -> Result<Url> {
    let mut u = Url::parse("https://html.duckduckgo.com/html/")?;
    u.query_pairs_mut().append_pair("q", query);
    Ok(u)
}

pub struct Network {
    stealth: bool,
}
impl Network {
    pub fn new() -> Self {
        Self { stealth: true }
    }
    fn route(&self) -> &'static str {
        "direct (IP exposed)"
    }
    fn fetch(&self, mut url: Url, debug: bool, mut form: Option<&str>) -> Result<(Url, String)> {
        let agent = if self.stealth {
            AGENTS[fastrand::usize(..AGENTS.len())]
        } else {
            "Darkelf CLI/2.0"
        };
        // New client per navigation: no cookie store, environment proxies or automatic redirects.
        let client = Client::builder()
            .no_proxy()
            .redirect(Policy::none())
            .referer(false)
            .user_agent(agent)
            .connect_timeout(Duration::from_secs(12))
            .timeout(Duration::from_secs(40))
            .build()?;
        for _ in 0..=5 {
            validate(&url)?;
            if self.stealth {
                thread::sleep(Duration::from_millis(fastrand::u64(1000..=2500)));
            }
            let request = match form {
                Some(q) => {
                    let mut encoded = url::form_urlencoded::Serializer::new(String::new());
                    encoded.append_pair("q", q);
                    client
                        .post(url.clone())
                        .header("Content-Type", "application/x-www-form-urlencoded")
                        .body(encoded.finish())
                }
                None => client.get(url.clone()),
            };
            let response = request
                .header("Accept", "text/html,application/xhtml+xml,text/plain;q=0.9")
                .header("Accept-Language", "en-US,en;q=0.8")
                .header("Accept-Encoding", "identity")
                .send()?;
            if debug {
                eprintln!(
                    "  {} {}: HTTP {} via {}",
                    if form.is_some() { "POST" } else { "GET" },
                    url.host_str().unwrap_or("unknown"),
                    response.status(),
                    self.route()
                );
            }
            if response.status().is_redirection() {
                let next = url.join(
                    response
                        .headers()
                        .get(reqwest::header::LOCATION)
                        .context("Missing redirect location")?
                        .to_str()?,
                )?;
                validate(&next)?;
                ensure!(
                    form.is_none()
                        || url.origin() == next.origin()
                        || matches!(response.status().as_u16(), 301..=303),
                    "Cross-origin POST redirect blocked"
                );
                ensure!(
                    url.scheme() != "https" || next.scheme() == "https",
                    "HTTPS downgrade blocked"
                );
                if matches!(response.status().as_u16(), 301..=303) {
                    form = None;
                }
                url = next;
                continue;
            }
            let status = response.status();
            ensure!(
                status.is_success(),
                "{} returned HTTP {}",
                url.host_str().unwrap_or("unknown"),
                status
            );
            ensure!(
                response
                    .headers()
                    .get(reqwest::header::CONTENT_ENCODING)
                    .and_then(|v| v.to_str().ok())
                    .is_none_or(|v| v.eq_ignore_ascii_case("identity")),
                "Unsupported response compression"
            );
            let content_type = response
                .headers()
                .get(reqwest::header::CONTENT_TYPE)
                .and_then(|v| v.to_str().ok())
                .unwrap_or("");
            ensure!(
                content_type.is_empty()
                    || content_type.starts_with("text/")
                    || content_type.starts_with("application/xhtml+xml"),
                "Unsupported non-text response"
            );
            let mut bytes = Vec::new();
            response
                .take((MAX_BODY + 1) as u64)
                .read_to_end(&mut bytes)?;
            ensure!(bytes.len() <= MAX_BODY, "Page exceeds safe size limit");
            return Ok((url, String::from_utf8_lossy(&bytes).into_owned()));
        }
        bail!("Too many redirects")
    }
    fn page(&self, url: Url, debug: bool) -> Result<Page> {
        let (url, body) = self.fetch(url, debug, None)?;
        Ok(Page::parse(url, &body))
    }
    fn search(&self, query: &str, debug: bool) -> Result<Page> {
        let mut lite = Url::parse("https://lite.duckduckgo.com/lite/")?;
        lite.query_pairs_mut().append_pair("q", query);
        let mut brave = Url::parse("https://search.brave.com/search")?;
        brave.query_pairs_mut().append_pair("q", query);
        let attempts = [
            ("DuckDuckGo HTML", search_url(query)?, None),
            ("DuckDuckGo Lite", lite, None),
            (
                "DuckDuckGo HTML POST",
                Url::parse("https://html.duckduckgo.com/html/")?,
                Some(query),
            ),
            ("Brave Search", brave, None),
        ];
        let mut diagnostics = Vec::new();
        let mut ddg_challenged = false;
        for (name, url, form) in attempts {
            if ddg_challenged && name.starts_with("DuckDuckGo") {
                continue;
            }
            match self.fetch(url, debug, form) {
                Ok((url, body)) => {
                    if is_challenge(&body) {
                        diagnostics.push(format!("{name}: access challenge"));
                        if name.starts_with("DuckDuckGo") {
                            ddg_challenged = true;
                        }
                        continue;
                    }
                    let page = Page::parse_search(url, &body);
                    let n = page.links.len();
                    if n > 0 {
                        if debug {
                            eprintln!("  {name}: parsed {n} result(s)");
                        }
                        return Ok(page);
                    }
                    diagnostics.push(format!("{name}: no recognizable result links"));
                }
                Err(e) => diagnostics.push(format!("{name}: {}", clean(&e.to_string()))),
            }
        }
        bail!("Search unavailable. {}", diagnostics.join("; "))
    }
    pub fn check_search(&self) -> Result<()> {
        let page = self.search("Rust programming language", true)?;
        println!(
            "Verified search: {} result(s) via {}",
            page.links.len(),
            self.route()
        );
        for (i, link) in page.links.iter().take(3).enumerate() {
            println!("[{}] {} — {}", i + 1, link.label, link.url);
        }
        Ok(())
    }
}
#[derive(Clone, Debug)]
struct Link {
    label: String,
    url: Url,
}
#[derive(Clone, Debug)]
struct Block {
    text: String,
    heading: Option<usize>,
}
#[derive(Clone, Debug)]
struct Page {
    url: Url,
    title: String,
    blocks: Vec<Block>,
    links: Vec<Link>,
}
fn visible_text(el: ElementRef<'_>) -> String {
    let mut parts = Vec::new();
    for node in el.descendants() {
        if let Some(t) = node.value().as_text() {
            if node.ancestors().any(|n| {
                n.value().as_element().is_some_and(|e| {
                    matches!(
                        e.name(),
                        "script" | "style" | "noscript" | "template" | "iframe"
                    ) || e.attr("hidden").is_some()
                        || e.attr("aria-hidden") == Some("true")
                })
            }) {
                continue;
            }
            parts.push(t.to_string());
        }
    }
    compact(&parts.join(" "))
}
fn is_challenge(body: &str) -> bool {
    let html = Html::parse_document(body);
    let selector=Selector::parse("form[action*='anomaly'], #challenge-form, #captcha-form, .anomaly-modal, .g-recaptcha, .h-captcha").expect("static selector");
    if html.select(&selector).next().is_some() {
        return true;
    }
    let title = Selector::parse("title").expect("static selector");
    html.select(&title)
        .next()
        .map(visible_text)
        .is_some_and(|t| {
            let t = t.to_lowercase();
            [
                "just a moment",
                "captcha",
                "access denied",
                "verify you are human",
            ]
            .iter()
            .any(|v| t.contains(*v))
        })
}
impl Page {
    // Search-only extraction: result cards only, never navigation links.
    fn parse_search(url: Url, body: &str) -> Self {
        let doc = Html::parse_document(body);
        let mut links = Vec::new();
        let mut blocks = Vec::new();
        let mut seen = HashSet::new();
        let title = doc
            .select(&Selector::parse("title").expect("static selector"))
            .next()
            .map(visible_text)
            .unwrap_or_else(|| "Search Results".into());
        let anchors=Selector::parse("a.result__a, .result__title a[href], a.result-link, a.heading-serpresult, a.result-header, .snippet a.title[href]").expect("static selector");
        let snippets=Selector::parse(".result__snippet, .snippet-content, .description, .snippet-description, .result-snippet").expect("static selector");
        for a in doc.select(&anchors) {
            let Some(raw) = a.value().attr("href") else {
                continue;
            };
            let Ok(target) = resolve(&url, raw) else {
                continue;
            };
            let label = visible_text(a);
            if label.is_empty()
                || target.host_str() == url.host_str()
                || !seen.insert(target.to_string())
            {
                continue;
            }
            let n = links.len() + 1;
            links.push(Link {
                label: label.clone(),
                url: target.clone(),
            });
            blocks.push(Block {
                text: format!("[{n}] {label}"),
                heading: Some(2),
            });
            // Limit ancestor scope to one result card, not the whole page.
            if let Some(card) = a.ancestors().filter_map(ElementRef::wrap).find(|e| {
                e.value().attr("class").is_some_and(|c| {
                    c.split_whitespace()
                        .any(|w| matches!(w, "result" | "snippet" | "result-snippet"))
                })
            }) && let Some(snippet) = card.select(&snippets).next()
            {
                let text = visible_text(snippet);
                if !text.is_empty() {
                    blocks.push(Block {
                        text,
                        heading: None,
                    });
                }
            }
            blocks.push(Block {
                text: target.to_string(),
                heading: None,
            });
            blocks.push(Block {
                text: DIVIDER.into(),
                heading: None,
            });
            if links.len() >= MAX_LINKS || blocks.len() >= MAX_BLOCKS {
                break;
            }
        }
        if blocks.last().is_some_and(|b| b.text == DIVIDER) {
            blocks.pop();
        }
        Self {
            url,
            title,
            blocks,
            links,
        }
    }
    fn parse(url: Url, body: &str) -> Self {
        let html = Html::parse_document(body);
        let title = html
            .select(&Selector::parse("title").expect("static selector"))
            .next()
            .map(visible_text)
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| url.to_string());
        let mut links = Vec::new();
        let mut seen = HashSet::new();
        let preferred = Selector::parse("a.result__a, a.result-link").expect("static selector");
        let all = Selector::parse("a[href]").expect("static selector");
        for a in html.select(&preferred).chain(html.select(&all)) {
            let Some(href) = a.value().attr("href") else {
                continue;
            };
            let label = visible_text(a);
            if label.is_empty() {
                continue;
            }
            if let Ok(url) = resolve(&url, href)
                && seen.insert(url.to_string())
            {
                links.push(Link { label, url });
                if links.len() >= MAX_LINKS {
                    break;
                }
            }
        }
        let mut blocks: Vec<Block> = Vec::new();
        let results = Selector::parse(".result").expect("static selector");
        let result_link = Selector::parse("a.result__a").expect("static selector");
        let snippet = Selector::parse(".result__snippet").expect("static selector");
        for result in html.select(&results) {
            if let Some(a) = result.select(&result_link).next() {
                let label = visible_text(a);
                let number = a
                    .value()
                    .attr("href")
                    .and_then(|h| resolve(&url, h).ok())
                    .and_then(|u| links.iter().position(|l| l.url == u))
                    .map(|n| n + 1);
                let Some(n) = number else {
                    continue;
                };
                let text = format!("[{n}] {label}");
                blocks.push(Block {
                    text,
                    heading: Some(2),
                });
                if let Some(s) = result.select(&snippet).next() {
                    blocks.push(Block {
                        text: visible_text(s),
                        heading: None,
                    });
                }
                blocks.push(Block {
                    text: links[n - 1].url.to_string(),
                    heading: None,
                });
                blocks.push(Block {
                    text: DIVIDER.into(),
                    heading: None,
                });
            }
            if blocks.len() >= MAX_BLOCKS {
                break;
            }
        }
        if blocks.is_empty() {
            let lite = Selector::parse("a.result-link").expect("static selector");
            for a in html.select(&lite) {
                let number = a
                    .value()
                    .attr("href")
                    .and_then(|h| resolve(&url, h).ok())
                    .and_then(|u| links.iter().position(|l| l.url == u))
                    .map(|i| i + 1);
                let Some(n) = number else {
                    continue;
                };
                blocks.push(Block {
                    text: format!("[{n}] {}", visible_text(a)),
                    heading: Some(2),
                });
                blocks.push(Block {
                    text: links[n - 1].url.to_string(),
                    heading: None,
                });
                blocks.push(Block {
                    text: DIVIDER.into(),
                    heading: None,
                });
                if blocks.len() >= MAX_BLOCKS {
                    break;
                }
            }
        }
        if blocks.is_empty() {
            let selector =
                Selector::parse("h1,h2,h3,h4,p,li,pre,blockquote").expect("static selector");
            let main_selector =
                Selector::parse("main,article,[role='main']").expect("static selector");
            let root = html
                .select(&main_selector)
                .next()
                .unwrap_or_else(|| html.root_element());
            for el in root.select(&selector) {
                if el.ancestors().any(|n| {
                    n.value().as_element().is_some_and(|e| {
                        matches!(e.name(), "nav" | "footer" | "script" | "style" | "template")
                    })
                }) {
                    continue;
                }
                let mut value = visible_text(el);
                if value.is_empty() {
                    continue;
                }
                if let Some((i, l)) = links
                    .iter()
                    .enumerate()
                    .find(|(_, l)| l.label.chars().count() >= 3 && value.contains(&l.label))
                {
                    value = value.replacen(&l.label, &format!("[{}] {}", i + 1, l.label), 1);
                }
                let heading = match el.value().name() {
                    "h1" => Some(1),
                    "h2" => Some(2),
                    "h3" => Some(3),
                    "h4" => Some(4),
                    _ => None,
                };
                if heading.is_none() {
                    let n = blocks.iter().filter(|b| b.text == DIVIDER).count() + 1;
                    value = format!("[{n}] {value}");
                }
                blocks.push(Block {
                    text: value,
                    heading,
                });
                if heading.is_none() {
                    blocks.push(Block {
                        text: DIVIDER.into(),
                        heading: None,
                    });
                }
                if blocks.len() >= MAX_BLOCKS {
                    break;
                }
            }
            if blocks.is_empty() {
                let body_selector = Selector::parse("body").expect("static selector");
                let fallback = html
                    .select(&body_selector)
                    .next()
                    .map(visible_text)
                    .unwrap_or_else(|| compact(body));
                blocks.push(Block {
                    text: fallback,
                    heading: None,
                });
            }
        }
        if blocks.last().is_some_and(|b| b.text == DIVIDER) {
            blocks.pop();
        }
        Self {
            url,
            title,
            blocks,
            links,
        }
    }
    fn markdown(&self) -> String {
        let mut out = format!("# {}\n\nSource: {}\n\n", self.title, self.url);
        for b in &self.blocks {
            if let Some(h) = b.heading {
                out.push_str(&"#".repeat(h));
                out.push(' ');
            }
            out.push_str(&b.text);
            out.push_str("\n\n");
        }
        out.push_str("## Links\n");
        for (i, l) in self.links.iter().enumerate() {
            out.push_str(&format!("{}. {} — {}\n", i + 1, l.label, l.url));
        }
        out
    }
}
fn wrap(s: &str, width: usize) -> Vec<String> {
    let width = width.max(1);
    let mut lines = vec![];
    let mut line = String::new();
    let mut n = 0;
    for word in s.split_whitespace() {
        let w = word.chars().map(|c| c.width().unwrap_or(0)).sum::<usize>();
        if n > 0 && n + 1 + w > width {
            lines.push(std::mem::take(&mut line));
            n = 0;
        }
        if n > 0 {
            line.push(' ');
            n += 1;
        }
        for c in word.chars() {
            let cw = c.width().unwrap_or(0);
            if n > 0 && n + cw > width {
                lines.push(std::mem::take(&mut line));
                n = 0;
            }
            line.push(c);
            n += cw;
        }
    }
    if !line.is_empty() || lines.is_empty() {
        lines.push(line);
    }
    lines
}
#[derive(Clone, Copy)]
struct Theme {
    border: Color,
    header: Color,
    footer: Color,
    content: Color,
    highlight: Color,
    link: Color,
    divider: Color,
    link_bold: bool,
}
impl Theme {
    fn get(n: usize) -> Self {
        let c = Color::AnsiValue;
        match n {
            0 => Self {
                border: c(13),
                header: c(13),
                footer: c(13),
                content: c(7),
                highlight: c(6),
                link: c(14),
                divider: c(6),
                link_bold: false,
            },
            1 => Self {
                border: c(10),
                header: c(10),
                footer: c(10),
                content: c(7),
                highlight: c(10),
                link: c(2),
                divider: c(10),
                link_bold: true,
            },
            2 => Self {
                border: c(15),
                header: c(12),
                footer: c(12),
                content: c(0),
                highlight: c(3),
                link: c(12),
                divider: c(3),
                link_bold: false,
            },
            _ => Self {
                border: c(12),
                header: c(12),
                footer: c(12),
                content: c(7),
                highlight: c(6),
                link: c(12),
                divider: c(6),
                link_bold: false,
            },
        }
    }
}
struct Row {
    text: String,
    color: Color,
    bold: bool,
    underline: bool,
    reverse: bool,
    prefix_color: Option<Color>,
}
impl Row {
    fn new(text: String, color: Color, bold: bool, underline: bool) -> Self {
        Self {
            text,
            color,
            bold,
            underline,
            reverse: false,
            prefix_color: None,
        }
    }
}
fn terminal_width() -> usize {
    (terminal::size().unwrap_or((80, 24)).0 as usize).max(28)
}
fn cell_width(s: &str) -> usize {
    s.chars().map(|c| c.width().unwrap_or(0)).sum()
}
fn styled(
    out: &mut impl Write,
    text: &str,
    color: Color,
    bold: bool,
    underline: bool,
) -> Result<()> {
    // Rich uses classic SGR 30–37 and 90–97 for its named terminal colors.
    // Do not emit indexed 38;5 escape sequences for these colors.
    let Color::AnsiValue(i) = color else {
        bail!("Unexpected theme color");
    };
    ensure!(i < 16, "Expected a standard ANSI theme color");
    let code = if i < 8 { 30 + i } else { 90 + i - 8 };
    let mut codes = Vec::new();
    if bold {
        codes.push("1".to_string());
    }
    if underline {
        codes.push("4".to_string());
    }
    codes.push(code.to_string());
    write!(out, "\x1b[{}m{text}\x1b[0m", codes.join(";"))?;
    Ok(())
}
fn panel(
    out: &mut impl Write,
    width: usize,
    title: &str,
    border: Color,
    rows: &[Row],
) -> Result<()> {
    let interior = width.saturating_sub(2);
    let top = if title.is_empty() {
        format!("╭{}╮", "─".repeat(interior))
    } else {
        let t = format!(" {title} ");
        let rest = interior.saturating_sub(cell_width(&t));
        format!(
            "╭{}{}{}╮",
            "─".repeat(rest / 2),
            t,
            "─".repeat(rest - rest / 2)
        )
    };
    styled(out, &top, border, false, false)?;
    writeln!(out)?;
    for row in rows {
        styled(out, "│ ", border, false, false)?;
        if row.reverse {
            execute!(out, SetAttribute(Attribute::Reverse))?;
        }
        if let Some(color) = row.prefix_color
            && let Some((number, label)) = row.text.split_once(' ')
        {
            styled(out, &format!("{number} "), color, false, false)?;
            styled(out, label, row.color, row.bold, row.underline)?;
        } else if row.bold
            && let Some(suffix) = row.text.strip_prefix("Darkelf CLI Browser | Tab ")
        {
            styled(out, "Darkelf CLI Browser", row.color, true, false)?;
            write!(out, " | Tab {suffix}")?;
        } else {
            styled(out, &row.text, row.color, row.bold, row.underline)?;
        }
        let pad = width.saturating_sub(4 + cell_width(&row.text));
        write!(out, "{}", " ".repeat(pad))?;
        styled(out, " │", border, false, false)?;
        writeln!(out)?;
    }
    styled(
        out,
        &format!("╰{}╯", "─".repeat(interior)),
        border,
        false,
        false,
    )?;
    writeln!(out)?;
    Ok(())
}
fn centered_spans(
    out: &mut impl Write,
    spans: &[(String, Color, bool)],
    width: usize,
) -> Result<()> {
    let mut lines: Vec<Vec<(String, Color, bool)>> = vec![Vec::new()];
    let mut used = 0;
    for (text, color, bold) in spans {
        for ch in text.chars() {
            let n = ch.width().unwrap_or(0);
            if used + n > width {
                lines.push(Vec::new());
                used = 0;
            }
            let line = lines.last_mut().expect("one line");
            if let Some((last, c, b)) = line.last_mut()
                && *c == *color
                && *b == *bold
            {
                last.push(ch);
            } else {
                line.push((ch.to_string(), *color, *bold));
            }
            used += n;
        }
    }
    for line in lines {
        let len: usize = line.iter().map(|(s, _, _)| cell_width(s)).sum();
        write!(out, "{}", " ".repeat(width.saturating_sub(len) / 2))?;
        for (text, color, bold) in line {
            styled(out, &text, color, bold, false)?;
        }
        writeln!(out)?;
    }
    Ok(())
}
fn footer(out: &mut impl Write, width: usize, theme: Theme) -> Result<()> {
    styled(out, &"─".repeat(width), theme.divider, false, false)?;
    writeln!(out)?;
    // Wrap whole shortcut labels rather than splitting a label across lines.
    let mut line = String::new();
    let mut lines = Vec::new();
    for command in FOOTER {
        if !line.is_empty() && cell_width(&line) + 2 + cell_width(command) > width {
            lines.push(std::mem::take(&mut line));
        }
        if !line.is_empty() {
            line.push_str("  ");
        }
        line.push_str(command);
    }
    if !line.is_empty() {
        lines.push(line);
    }
    for line in lines {
        let pad = width.saturating_sub(cell_width(&line)) / 2;
        write!(out, "{}", " ".repeat(pad))?;
        if let Some(prefix) = line.strip_suffix("[Q] Quit") {
            styled(out, prefix, theme.footer, true, false)?;
            styled(out, "[Q] Quit", Color::AnsiValue(1), true, false)?;
        } else {
            styled(out, &line, theme.footer, true, false)?;
        }
        writeln!(out)?;
    }
    Ok(())
}
fn page_rows(blocks: &[Block], width: usize, theme: Theme, query: &str) -> Vec<Row> {
    let mut rows = Vec::new();
    let query = query.to_lowercase();
    for b in blocks {
        if b.text == DIVIDER {
            rows.push(Row::new(String::new(), theme.content, false, false));
            rows.push(Row::new("═".repeat(width), theme.divider, true, false));
            rows.push(Row::new(String::new(), theme.content, false, false));
            continue;
        }
        let number = b
            .text
            .strip_prefix('[')
            .and_then(|s| s.split_once(']'))
            .is_some_and(|(n, _)| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()));
        let heading = b.heading.is_some();
        let color = if number {
            theme.link
        } else if heading {
            theme.highlight
        } else {
            theme.content
        };
        for (i, text) in wrap(&b.text, width).into_iter().enumerate() {
            let reverse = !query.is_empty() && text.to_lowercase().contains(&query);
            let mut row = Row::new(
                text,
                color,
                if number { theme.link_bold } else { heading },
                number,
            );
            if number && i == 0 {
                row.prefix_color = Some(theme.highlight);
            }
            row.reverse = reverse;
            rows.push(row);
        }
        if number || heading {
            rows.push(Row::new(String::new(), theme.content, false, false));
        }
    }
    rows
}

struct RawGuard;
impl Drop for RawGuard {
    fn drop(&mut self) {
        let _ = terminal::disable_raw_mode();
    }
}
fn key() -> Result<KeyCode> {
    terminal::enable_raw_mode()?;
    let _guard = RawGuard;
    loop {
        match event::read()? {
            Event::Key(k) if k.kind == KeyEventKind::Press => {
                if k.code == KeyCode::Char('c') && k.modifiers.contains(KeyModifiers::CONTROL) {
                    return Ok(KeyCode::Esc);
                }
                return Ok(k.code);
            }
            Event::Resize(_, _) => return Ok(KeyCode::Null),
            _ => {}
        }
    }
}
fn wait() -> Result<()> {
    print!("\nPress any key to return...");
    io::stdout().flush()?;
    let _ = key()?;
    Ok(())
}
#[derive(Default)]
struct Tab {
    page: Option<Page>,
    back: Vec<Page>,
    forward: Vec<Page>,
}
pub struct Browser {
    tabs: Vec<Tab>,
    active: usize,
    theme: usize,
    history: Vec<Url>,
    scroll: usize,
    query: String,
    match_index: Option<usize>,
    message: String,
}
impl Browser {
    pub fn new() -> Self {
        Self {
            tabs: vec![Tab::default()],
            active: 0,
            theme: 3,
            history: Vec::new(),
            scroll: 0,
            query: String::new(),
            match_index: None,
            message: String::new(),
        }
    }
    pub fn with_theme(mut self, theme: usize) -> Self {
        self.theme = theme.min(3);
        self
    }
    fn page(&self) -> Option<&Page> {
        self.tabs[self.active].page.as_ref()
    }
    fn reset_view(&mut self) {
        self.scroll = 0;
        self.query.clear();
        self.match_index = None;
    }
    fn record(&mut self, page: Page) {
        if self.history.len() >= MAX_HISTORY {
            self.history.remove(0);
        }
        self.history.push(page.url.clone());
        let tab = &mut self.tabs[self.active];
        if let Some(old) = tab.page.replace(page) {
            if tab.back.len() >= MAX_TAB_HISTORY {
                tab.back.remove(0);
            }
            tab.back.push(old);
        }
        tab.forward.clear();
        self.reset_view();
    }
    fn go(&mut self, net: &Network, raw: &str) -> Result<()> {
        let page = net.page(normal_url(raw)?, false)?;
        self.record(page);
        Ok(())
    }
    fn search(&mut self, net: &Network) -> Result<()> {
        let q = super::prompt("Search DuckDuckGo: ")?;
        if !q.is_empty() {
            match net.search(&q, false) {
                Ok(mut page) => {
                    let engine = if page.url.host_str() == Some("search.brave.com") {
                        "Brave Search"
                    } else {
                        "DuckDuckGo"
                    };
                    page.title = format!("Search {engine}: {q}");
                    self.record(page);
                }
                Err(e) => {
                    let page = Page {
                        url: search_url(&q)?,
                        title: format!("Search DuckDuckGo: {q}"),
                        blocks: vec![
                            Block {
                                text: "Search unavailable".into(),
                                heading: Some(2),
                            },
                            Block {
                                text: clean(&e.to_string()),
                                heading: None,
                            },
                            Block {
                                text: format!(
                                    "Press F to retry, or U to open a URL. Network: {}.",
                                    net.route()
                                ),
                                heading: None,
                            },
                        ],
                        links: Vec::new(),
                    };
                    self.record(page);
                }
            }
        }
        Ok(())
    }
    fn back(&mut self) {
        let t = &mut self.tabs[self.active];
        if let Some(old) = t.back.pop() {
            if let Some(current) = t.page.replace(old) {
                t.forward.push(current);
            }
            self.reset_view();
        }
    }
    fn forward(&mut self) {
        let t = &mut self.tabs[self.active];
        if let Some(next) = t.forward.pop() {
            if let Some(current) = t.page.replace(next) {
                t.back.push(current);
            }
            self.reset_view();
        }
    }
    fn render(&mut self) -> Result<()> {
        let width = terminal_width();
        let mut out = io::stdout();
        let theme = Theme::get(self.theme);
        execute!(out, Clear(ClearType::All), MoveTo(0, 0))?;
        let count = self.page().map_or(0, |p| p.blocks.len());
        let pages = count.div_ceil(PAGE_SIZE).max(1);
        self.scroll = self.scroll.min(pages - 1);
        self.header(&mut out, width, theme)?;
        if let Some(p) = self.page() {
            let start = self.scroll * PAGE_SIZE;
            let rows = page_rows(
                &p.blocks[start..count.min(start + PAGE_SIZE)],
                width - 4,
                theme,
                &self.query,
            );
            panel(&mut out, width, "📰 Page Content", theme.border, &rows)?;
            let label = format!("-- Page {}/{} --", self.scroll + 1, pages);
            styled(
                &mut out,
                &format!("{:>width$}", label),
                theme.footer,
                true,
                false,
            )?;
            writeln!(out)?;
        }
        footer(&mut out, width, theme)?;
        let mut tabs = vec![("Open Tabs: ".to_string(), theme.highlight, true)];
        for (i, t) in self.tabs.iter().enumerate() {
            if let Some(p) = &t.page {
                let active = i == self.active;
                tabs.push((
                    format!(
                        "{}. {} {}  ",
                        i + 1,
                        p.title,
                        if active { "*" } else { " " }
                    ),
                    if active {
                        theme.highlight
                    } else {
                        theme.footer
                    },
                    false,
                ));
            }
        }
        if tabs.len() > 1 {
            centered_spans(&mut out, &tabs, width)?;
        }
        if !self.message.is_empty() {
            styled(&mut out, &self.message, Color::AnsiValue(3), false, false)?;
            writeln!(out)?;
        }
        out.flush()?;
        Ok(())
    }
    fn header(&self, out: &mut impl Write, width: usize, theme: Theme) -> Result<()> {
        if let Some(p) = self.page() {
            let mut rows = Vec::new();
            rows.extend(
                wrap(
                    &format!(
                        "Darkelf CLI Browser | Tab {}/{}",
                        self.active + 1,
                        self.tabs.len()
                    ),
                    width - 4,
                )
                .into_iter()
                .map(|s| Row::new(s, theme.header, true, false)),
            );
            rows.extend(
                wrap(&p.title, width - 4)
                    .into_iter()
                    .map(|s| Row::new(s, theme.link, theme.link_bold, true)),
            );
            panel(out, width, "", theme.border, &rows)?;
        } else {
            panel(
                out,
                width,
                "Darkelf CLI Browser",
                theme.border,
                &[Row::new(
                    "No page loaded.".into(),
                    theme.content,
                    false,
                    false,
                )],
            )?;
        }
        Ok(())
    }
    fn links_view(&mut self, net: &Network) -> Result<()> {
        let width = terminal_width();
        let theme = Theme::get(self.theme);
        let mut out = io::stdout();
        self.header(&mut out, width, theme)?;
        let mut rows = Vec::new();
        if let Some(p) = self.page() {
            for (i, l) in p.links.iter().enumerate() {
                for text in wrap(&format!("[{}] {}", i + 1, l.label), width - 4) {
                    rows.push(Row::new(text, theme.highlight, true, false));
                }
                for text in wrap(l.url.as_str(), width - 4) {
                    rows.push(Row::new(text, theme.link, theme.link_bold, true));
                }
                rows.push(Row::new("═".repeat(width - 4), theme.divider, true, false));
            }
        }
        if rows.is_empty() {
            rows.push(Row::new(
                "No links found.".into(),
                theme.highlight,
                false,
                false,
            ));
        }
        panel(&mut out, width, "Links", theme.border, &rows)?;
        footer(&mut out, width, theme)?;
        println!("\n[O] Open link by number | [E] Export links | Any key to return.");
        match key()? {
            KeyCode::Char('o' | 'O') => {
                let n = super::prompt("Open link #: ")?.parse()?;
                self.open_link(net, n)?;
            }
            KeyCode::Char('e' | 'E') => {
                self.message = format!("Links exported to {}", self.export()?.display());
            }
            KeyCode::Char(c) if c.is_ascii_digit() => {
                self.open_link(net, c.to_digit(10).unwrap_or(0) as usize)?
            }
            _ => {}
        }
        Ok(())
    }
    fn open_link(&mut self, net: &Network, n: usize) -> Result<()> {
        let url = self
            .page()
            .and_then(|p| n.checked_sub(1).and_then(|i| p.links.get(i)))
            .context("Invalid link number")?
            .url
            .clone();
        self.record(net.page(url, false)?);
        Ok(())
    }
    fn export(&self) -> Result<PathBuf> {
        let p = self.page().context("No page loaded")?;
        let stamp = SystemTime::now().duration_since(UNIX_EPOCH)?.as_millis();
        let path = PathBuf::from(format!("darkelf_links_{stamp}.txt"));
        let mut opts = OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        let mut f = opts.open(&path)?;
        for (i, l) in p.links.iter().enumerate() {
            writeln!(f, "{}. {} - {}", i + 1, l.label, l.url)?;
        }
        Ok(path)
    }
    fn find(&mut self, backwards: bool) {
        let q = self.query.to_lowercase();
        if q.is_empty() {
            return;
        }
        let Some(p) = self.page() else {
            return;
        };
        let matches = p
            .blocks
            .iter()
            .enumerate()
            .filter_map(|(i, b)| b.text.to_lowercase().contains(&q).then_some(i))
            .collect::<Vec<_>>();
        if matches.is_empty() {
            self.message = "No matches".into();
            return;
        }
        let index = match self.match_index {
            None => 0,
            Some(i) if backwards => (i + matches.len() - 1) % matches.len(),
            Some(i) => (i + 1) % matches.len(),
        };
        self.match_index = Some(index);
        self.scroll = matches[index] / PAGE_SIZE;
    }
    fn headings(&mut self) -> Result<()> {
        let p = self.page().context("No page loaded")?;
        let hs = p
            .blocks
            .iter()
            .filter(|b| b.heading.is_some())
            .map(|b| b.text.clone())
            .collect::<Vec<_>>();
        for (i, h) in hs.iter().enumerate() {
            println!("{}. {h}", i + 1);
        }
        let n = super::prompt("Jump to heading #: ")?;
        if let Ok(n) = n.parse::<usize>()
            && let Some(h) = n.checked_sub(1).and_then(|i| hs.get(i))
            && let Some(pos) = self
                .page()
                .and_then(|p| p.blocks.iter().position(|b| &b.text == h))
        {
            self.scroll = pos / PAGE_SIZE;
        }
        Ok(())
    }
    fn tabs(&mut self) -> Result<()> {
        println!("\n\x1b[1;35mOpen Tabs:\x1b[0m");
        for (i, t) in self.tabs.iter().enumerate() {
            println!(
                "{} {} {}",
                i + 1,
                if i == self.active { "*" } else { " " },
                t.page.as_ref().map_or("New tab", |p| p.title.as_str())
            );
        }
        let choice = super::prompt("Enter tab number, 'n' for new or 'x' to close tab: ")?;
        match choice.as_str() {
            "n" if self.tabs.len() < MAX_TABS => {
                self.tabs.push(Tab::default());
                self.active = self.tabs.len() - 1;
                self.reset_view();
            }
            "x" => {
                self.tabs.remove(self.active);
                if self.tabs.is_empty() {
                    self.tabs.push(Tab::default());
                }
                self.active = self.active.min(self.tabs.len() - 1);
                self.reset_view();
            }
            _ => {
                if let Ok(n) = choice.parse::<usize>()
                    && n > 0
                    && n <= self.tabs.len()
                {
                    self.active = n - 1;
                    self.reset_view();
                }
            }
        }
        Ok(())
    }
    fn theme(&mut self) -> Result<()> {
        println!(
            "\n\x1b[1;36mChoose a theme:\x1b[0m\n  1. dark\n  2. hacker\n  3. light\n  4. blue"
        );
        let input = super::prompt("Theme name or number: ")?.to_lowercase();
        let names = ["dark", "hacker", "light", "blue"];
        let selected = names.iter().position(|v| *v == input).or_else(|| {
            input
                .parse::<usize>()
                .ok()
                .filter(|n| (1..=4).contains(n))
                .map(|n| n - 1)
        });
        if let Some(n) = selected {
            self.theme = n;
            self.message = format!("Theme set to {}.", names[n]);
        } else {
            self.message = format!("Invalid theme: {input}");
        }
        Ok(())
    }
    fn handle(&mut self, net: &Network, k: KeyCode) -> Result<()> {
        match k {
            KeyCode::Up | KeyCode::Char('w' | 'W' | 'k' | 'K') => {
                self.scroll = self.scroll.saturating_sub(1)
            }
            KeyCode::Down | KeyCode::Char('s' | 'S' | 'j' | 'J') => {
                self.scroll = self.scroll.saturating_add(1)
            }
            KeyCode::PageUp => self.scroll = self.scroll.saturating_sub(1),
            KeyCode::PageDown => self.scroll = self.scroll.saturating_add(1),
            KeyCode::Char('u' | 'U') => {
                let url = super::prompt("Enter URL: ")?;
                if !url.is_empty() {
                    self.go(net, &url)?;
                }
            }
            KeyCode::Char('o' | 'O') => {
                let n = super::prompt("Open link #: ")?.parse()?;
                self.open_link(net, n)?;
            }
            KeyCode::Char(c) if c.is_ascii_digit() => {
                self.open_link(net, c.to_digit(10).unwrap_or(0) as usize)?
            }
            KeyCode::Char('f' | 'F') => self.search(net)?,
            KeyCode::Char('b' | 'B') => self.back(),
            KeyCode::Char(']') => self.forward(),
            KeyCode::Char('h' | 'H') => {
                let width = terminal_width();
                let theme = Theme::get(self.theme);
                let mut out = io::stdout();
                let mut rows = Vec::new();
                if self.history.is_empty() {
                    rows.push(Row::new(
                        "No browsing history available.".into(),
                        Color::AnsiValue(2),
                        false,
                        false,
                    ));
                } else {
                    rows.push(Row::new("#     URL".into(), theme.header, true, false));
                    for (i, u) in self.history.iter().rev().take(20).enumerate() {
                        for text in wrap(&format!("{:<5} {}", i + 1, u), width - 4) {
                            rows.push(Row::new(text, theme.link, false, false));
                        }
                    }
                }
                panel(&mut out, width, "History", theme.border, &rows)?;
                footer(&mut out, width, theme)?;
                wait()?;
            }
            KeyCode::Char('T') => self.tabs()?,
            KeyCode::Char('t') => self.theme()?,
            KeyCode::Char('/') => {
                self.query = super::prompt("Search: ")?;
                self.match_index = None;
                self.find(false);
            }
            KeyCode::Char('n') => self.find(false),
            KeyCode::Char('N') => self.find(true),
            KeyCode::Char('g' | 'G') => self.headings()?,
            KeyCode::Char('m' | 'M') => {
                if let Some(p) = self.page() {
                    let width = terminal_width();
                    let theme = Theme::get(self.theme);
                    let rows = p
                        .markdown()
                        .lines()
                        .flat_map(|line| {
                            let heading = line.starts_with('#');
                            let display = line.trim_start_matches('#').trim_start();
                            if display == DIVIDER {
                                return vec![Row::new(
                                    "─".repeat(width - 4),
                                    theme.divider,
                                    false,
                                    false,
                                )];
                            }
                            wrap(display, width - 4)
                                .into_iter()
                                .map(|s| {
                                    Row::new(
                                        s,
                                        if heading { theme.header } else { theme.content },
                                        heading,
                                        false,
                                    )
                                })
                                .collect::<Vec<_>>()
                        })
                        .collect::<Vec<_>>();
                    panel(
                        &mut io::stdout(),
                        width,
                        "Markdown",
                        Color::AnsiValue(7),
                        &rows,
                    )?;
                }
                wait()?;
            }
            KeyCode::Char('l' | 'L') => self.links_view(net)?,
            KeyCode::Char('e' | 'E') => {
                self.message = format!("Links exported to {}", self.export()?.display());
            }
            KeyCode::Char('?') => {
                let width = terminal_width();
                let theme = Theme::get(self.theme);
                let mut out = io::stdout();
                self.header(&mut out, width, theme)?;
                let rows = HELP
                    .lines()
                    .flat_map(|s| wrap(s, width - 4))
                    .map(|s| Row::new(s, theme.content, false, false))
                    .collect::<Vec<_>>();
                panel(&mut out, width, "Help", theme.border, &rows)?;
                footer(&mut out, width, theme)?;
                wait()?;
            }
            _ => {}
        }
        Ok(())
    }
    pub fn run(mut self, net: &mut Network) -> Result<()> {
        println!("\x1b[1;36mWelcome to Darkelf Browser\x1b[0m\nType a search query to begin...\n");
        if let Err(e) = self.search(net) {
            self.message = clean(&e.to_string());
        }
        self.render()?;
        loop {
            let k = key()?;
            if matches!(k, KeyCode::Esc | KeyCode::Char('q' | 'Q')) {
                break;
            }
            let pages = self
                .page()
                .map_or(1, |p| p.blocks.len().div_ceil(PAGE_SIZE).max(1));
            let up = matches!(
                k,
                KeyCode::Up | KeyCode::PageUp | KeyCode::Char('w' | 'W' | 'k' | 'K')
            );
            let down = matches!(
                k,
                KeyCode::Down | KeyCode::PageDown | KeyCode::Char('s' | 'S' | 'j' | 'J')
            );
            if (up && self.scroll == 0) || (down && self.scroll + 1 >= pages) {
                continue;
            }
            let recognized = matches!(
                k,
                KeyCode::Up | KeyCode::Down | KeyCode::PageUp | KeyCode::PageDown | KeyCode::Null
            ) || matches!(k,KeyCode::Char(c) if c.is_ascii_digit()||"wWkKsSjJuUoOfFbB]hHTt/nNgGmMlLeE?".contains(c));
            if !recognized {
                continue;
            }
            self.message.clear();
            if let Err(e) = self.handle(net, k) {
                self.message = clean(&e.to_string());
            }
            self.render()?;
        }
        execute!(
            io::stdout(),
            ResetColor,
            Clear(ClearType::All),
            MoveTo(0, 0)
        )?;
        println!("Returning to main menu...");
        Ok(())
    }
}
pub fn preview_interface(theme: usize) -> Result<()> {
    let html = r#"
        <title>Search DuckDuckGo: example (offline preview)</title>
        <div class="result"><a class="result__a" href="https://example.org/">Example Domain</a><div class="result__snippet">A sample result showing numbered titles, snippets, URLs and the restored page divider.</div></div>
        <div class="result"><a class="result__a" href="https://example.net/">Example Network</a><div class="result__snippet">Offline preview only. No external connection has been made.</div></div>
        <div class="result"><a class="result__a" href="https://example.com/">Example Documentation</a><div class="result__snippet">The classic Darkelf browser panel and keyboard shortcut footer.</div></div>
    "#;
    let mut browser = Browser::new().with_theme(theme);
    browser.record(Page::parse(
        Url::parse("https://html.duckduckgo.com/html/?q=example")?,
        html,
    ));
    browser.render()
}
pub fn repl(net: &mut Network) -> Result<()> {
    println!("🧭 Darkelf CLI - Browser Mode\n");
    let mut last: Option<Page> = None;
    loop {
        let line = match super::prompt("darkelf> ") {
            Ok(s) => s,
            Err(_) => break,
        };
        let (cmd, arg) = line.split_once(' ').unwrap_or((&line, ""));
        let result: Result<()> = (|| {
            match cmd {
                "" => {}
                "exit" | "quit" => {}
                "help" => println!(
                    "\nCommands:\n  search <query>      - Search DuckDuckGo\n  open <url>          - Open a URL\n  debug <query>       - Debug search\n  stealth             - Toggle stealth mode\n  exit                - Quit\n  links               - List links\n  link <number>       - Open a link\n  markdown            - Markdown text\n"
                ),
                "stealth" => {
                    net.stealth = !net.stealth;
                    println!(
                        "🫥 Stealth {} · Network: {}",
                        if net.stealth { "ENABLED" } else { "DISABLED" },
                        net.route()
                    );
                }
                "search" | "debug" => {
                    ensure!(!arg.is_empty(), "Query required");
                    last = Some(net.search(arg, cmd == "debug")?);
                }
                "open" => {
                    last = Some(net.page(normal_url(arg)?, false)?);
                }
                "link" => {
                    let n: usize = arg.parse()?;
                    let u = last
                        .as_ref()
                        .and_then(|p| n.checked_sub(1).and_then(|i| p.links.get(i)))
                        .context("Invalid result number")?
                        .url
                        .clone();
                    last = Some(net.page(u, false)?);
                }
                "links" => {
                    if let Some(p) = &last {
                        for (i, l) in p.links.iter().enumerate() {
                            println!("[{}] {} — {}", i + 1, l.label, l.url);
                        }
                    }
                }
                "markdown" => {
                    if let Some(p) = &last {
                        println!("{}", p.markdown());
                    }
                }
                _ => println!("❓ Unknown command. Type 'help'"),
            }
            if matches!(cmd, "search" | "debug" | "open" | "link")
                && let Some(p) = &last
            {
                println!("\n📄 Title: {}", p.title);
                if matches!(cmd, "search" | "debug") {
                    for (i, l) in p.links.iter().enumerate() {
                        println!("  ▪ [{}] {} — {}", i + 1, l.label, l.url);
                    }
                    if p.links.is_empty() {
                        println!("  ▪ No results found for this query.");
                    }
                } else {
                    for b in &p.blocks {
                        if b.text != DIVIDER {
                            println!("  ▪ {}", b.text);
                        }
                    }
                }
            }
            Ok(())
        })();
        if matches!(cmd, "exit" | "quit") {
            println!("👋 Exiting Darkelf.");
            break;
        }
        if let Err(e) = result {
            eprintln!("Error: {}", clean(&e.to_string()));
        }
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn transport_is_direct() {
        assert_eq!(Network::new().route(), "direct (IP exposed)");
        assert!(normal_url("http://example.onion").is_err());
        assert!(normal_url("http://example.onion.").is_err());
    }
    #[test]
    fn original_theme_roles() {
        let expected = [
            [13, 13, 13, 7, 6, 14, 6],
            [10, 10, 10, 7, 10, 2, 10],
            [15, 12, 12, 0, 3, 12, 3],
            [12, 12, 12, 7, 6, 12, 6],
        ];
        for (i, row) in expected.into_iter().enumerate() {
            let t = Theme::get(i);
            assert_eq!(
                [
                    t.border,
                    t.header,
                    t.footer,
                    t.content,
                    t.highlight,
                    t.link,
                    t.divider
                ],
                row.map(Color::AnsiValue)
            );
            assert_eq!(t.link_bold, i == 1);
        }
    }
    #[test]
    fn original_rich_ansi_sequences() {
        for (index, code) in [
            (0, 30),
            (7, 37),
            (10, 92),
            (12, 94),
            (13, 95),
            (14, 96),
            (15, 97),
        ] {
            let mut out = Vec::new();
            styled(&mut out, "sample", Color::AnsiValue(index), true, true).unwrap();
            assert_eq!(
                String::from_utf8(out).unwrap(),
                format!("\x1b[1;4;{code}msample\x1b[0m")
            );
        }
        let mut blue = Vec::new();
        styled(&mut blue, "blue", Theme::get(3).border, false, false).unwrap();
        assert_eq!(blue.as_slice(), b"\x1b[94mblue\x1b[0m");
    }
    #[test]
    fn search_only_original_duckduckgo_markup() {
        let page = Page::parse_search(
            Url::parse("https://html.duckduckgo.com/html/").unwrap(),
            r#"<a href="/about">About</a><div class="result"><h2 class="result__title"><a href="/l/?uddg=https%3A%2F%2Fexample.org%2F">Example</a></h2><div class="result__snippet">Description</div></div>"#,
        );
        assert_eq!(page.links.len(), 1);
        assert_eq!(page.blocks[0].text, "[1] Example");
        assert_eq!(page.blocks[1].text, "Description");
        assert_eq!(page.blocks[2].text, "https://example.org/");
    }
    #[test]
    fn search_fallback_markup_and_challenge() {
        let lite = Page::parse_search(
            Url::parse("https://lite.duckduckgo.com/lite/").unwrap(),
            r#"<a class="result-link" href="https://example.org/">Example</a>"#,
        );
        assert_eq!(lite.links.len(), 1);
        let brave = Page::parse_search(
            Url::parse("https://search.brave.com/search").unwrap(),
            r#"<div class="snippet"><a class="heading-serpresult" href="https://example.net/">Example</a><div class="snippet-description">Snippet</div></div>"#,
        );
        assert_eq!(brave.links.len(), 1);
        assert!(is_challenge(
            r#"<html><form action="/anomaly.js"></form></html>"#
        ));
        assert!(!is_challenge("<html><title>Search results</title></html>"));
    }
    #[test]
    fn classic_panel_and_footer() {
        let theme = Theme::get(3);
        let mut out = Vec::new();
        panel(
            &mut out,
            80,
            "📰 Page Content",
            theme.border,
            &[Row::new("[1] Example".into(), theme.link, true, true)],
        )
        .unwrap();
        footer(&mut out, 80, theme).unwrap();
        let text = String::from_utf8(out).unwrap();
        for expected in [
            "╭",
            "╮",
            "│",
            "╰",
            "╯",
            "📰 Page Content",
            "[1] Example",
            "Prev/Next Page",
            "[E] Export Links",
            "[Q] Quit",
        ] {
            assert!(text.contains(expected), "{expected}");
        }
    }
    #[test]
    fn classic_result_cards() {
        let page = Page::parse(
            Url::parse("https://html.duckduckgo.com/html/").unwrap(),
            r#"<a href="/about">About</a><div class="result"><a class="result__a" href="https://example.org/">Example</a><div class="result__snippet">Snippet</div></div><div class="result"><a class="result__a" href="https://example.net/">Another</a></div>"#,
        );
        assert_eq!(page.links[0].url.as_str(), "https://example.org/");
        assert_eq!(page.blocks[0].text, "[1] Example");
        assert_eq!(page.blocks[1].text, "Snippet");
        assert_eq!(page.blocks[2].text, "https://example.org/");
        assert_eq!(page.blocks[3].text, DIVIDER);
        assert_eq!(page.blocks[4].text, "[2] Another");
    }
    #[test]
    fn unsafe_urls_are_rejected() {
        for s in [
            "file:///etc/passwd",
            "https://localhost",
            "http://127.0.0.1",
            "http://[::1]",
            "https://example.org:8443",
            "https://u:p@example.org",
            "https://x.doubleclick.net",
        ] {
            assert!(normal_url(s).is_err(), "{s}");
        }
        assert!(normal_url("https://example.org").is_ok());
    }
    #[test]
    fn result_links_and_snippets() {
        let p = Page::parse(
            Url::parse("https://html.duckduckgo.com/html/").unwrap(),
            r#"<title>Search</title><div class="result"><a class="result__a" href="//duckduckgo.com/l/?uddg=https%3A%2F%2Fexample.org%2F">Example</a><div class="result__snippet">A snippet</div></div>"#,
        );
        assert_eq!(p.links[0].url.as_str(), "https://example.org/");
        assert_eq!(p.blocks[0].text, "[1] Example");
        assert!(p.markdown().contains("A snippet"));
    }
    #[test]
    fn html_and_navigation_are_not_executed() {
        let p = Page::parse(
            Url::parse("https://example.org").unwrap(),
            "<title>Title</title><nav><p>Noise</p></nav><main><h1>Heading</h1><p>Useful <script>bad</script> text</p></main>",
        );
        let m = p.markdown();
        assert!(m.contains("# Heading"));
        assert!(m.contains("Useful text"));
        assert!(!m.contains("Noise"));
        assert!(!m.contains("bad"));
    }
    #[test]
    fn tabs_and_back_navigation() {
        let mut b = Browser::new();
        for host in ["one.org", "two.org"] {
            b.record(Page::parse(
                Url::parse(&format!("https://{host}")).unwrap(),
                "<p>content</p>",
            ));
        }
        b.back();
        assert_eq!(b.page().unwrap().url.host_str(), Some("one.org"));
        b.forward();
        assert_eq!(b.page().unwrap().url.host_str(), Some("two.org"));
    }
    #[test]
    fn unicode_wrapping() {
        assert_eq!(wrap("one two three", 7), vec!["one two", "three"]);
        assert_eq!(wrap("日本語", 4), vec!["日本", "語"]);
    }
    #[test]
    fn relative_and_unsafe_redirects() {
        let u = Url::parse("https://example.org/path/").unwrap();
        assert_eq!(
            resolve(&u, "/next").unwrap().as_str(),
            "https://example.org/next"
        );
        assert!(resolve(&u, "https://127.0.0.1").is_err());
    }
}
