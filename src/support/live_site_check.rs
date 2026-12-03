use std::collections::HashMap;

use laravel::http::client::{self, Response, reqwest};
use laravel::time::ToSpan;
use serde::Serialize;
use url::Url;

use crate::config::shop::ShopConfig;
use crate::support::public_pages::PublicPages;

const SECURITY_HEADERS: [&str; 5] = [
    "X-Content-Type-Options",
    "Referrer-Policy",
    "Permissions-Policy",
    "X-Frame-Options",
    "Strict-Transport-Security",
];

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct SiteCheckResult {
    pub check: String,
    pub passed: bool,
    pub detail: String,
}

pub struct LiveSiteCheck {
    base_url: String,
    staging: bool,
    responses: HashMap<String, Option<CachedResponse>>,
}

#[derive(Clone)]
struct CachedResponse {
    status: u16,
    body: String,
    headers: HashMap<String, String>,
}

impl CachedResponse {
    fn from_response(response: Response) -> Self {
        let status = response.status().as_u16();
        let body = response.text().into_owned();
        let mut headers = HashMap::new();

        for (name, value) in response.headers() {
            if let Ok(v) = value.to_str() {
                headers.insert(name.as_str().to_ascii_lowercase(), v.to_owned());
            }
        }

        Self { status, body, headers }
    }

    fn header(&self, name: &str) -> &str {
        self.headers
            .get(&name.to_ascii_lowercase())
            .map(String::as_str)
            .unwrap_or("")
    }
}

impl LiveSiteCheck {
    pub fn new(base_url: impl Into<String>, staging: bool) -> Self {
        Self {
            base_url: base_url.into(),
            staging,
            responses: HashMap::new(),
        }
    }

    pub async fn run(&mut self) -> Vec<SiteCheckResult> {
        let mut checks = Vec::new();

        for path in PublicPages::INDEXABLE {
            checks.extend(self.page(path, true).await);
        }

        for path in PublicPages::NOINDEX {
            checks.extend(self.page(path, false).await);
        }

        checks.push(
            self.redirect("/our-story/", "/our-story", "Trailing slashes redirect to the page")
                .await,
        );
        checks.push(
            self.redirect(
                "/delivery-and-refunds",
                "/delivery#refunds",
                "The old refunds page redirects",
            )
            .await,
        );

        if !self.staging {
            checks.push(self.www_redirect().await);
        }

        checks.push(self.security_headers().await);
        checks.push(self.sitemap().await);
        checks.push(self.robots().await);
        checks.push(self.live_feed().await);
        checks.push(self.health().await);

        checks
    }

    async fn page(&mut self, path: &str, indexable: bool) -> Vec<SiteCheckResult> {
        let response = self.get(path).await;

        let Some(resp) = response else {
            return vec![result(format!("{path} loads"), false, "no answer")];
        };

        if resp.status != 200 {
            return vec![result(format!("{path} loads"), false, resp.status.to_string())];
        }

        let canonical = extract_attr(&resp.body, "<link rel=\"canonical\" href=\"").unwrap_or_default();
        let expected = format!("{}{path}", laravel::config().section::<ShopConfig>().canonical_url());
        let robots_meta = extract_attr(&resp.body, "<meta name=\"robots\" content=\"").unwrap_or_default();
        let robots_header = resp.header("x-robots-tag").to_ascii_lowercase();

        let mut checks = vec![
            result(format!("{path} loads"), true, "200"),
            result(
                format!("{path} points search engines at the main address"),
                canonical == expected,
                format!("canonical {canonical}"),
            ),
        ];

        if self.staging {
            checks.push(result(
                format!("{path} is hidden from search engines"),
                robots_header.contains("noindex"),
                format!("X-Robots-Tag: {robots_header}"),
            ));
        } else if indexable {
            checks.push(result(
                format!("{path} can be indexed"),
                !robots_header.contains("noindex") && !robots_meta.contains("noindex"),
                format!("X-Robots-Tag: {robots_header}, robots: {robots_meta}"),
            ));
        } else {
            checks.push(result(
                format!("{path} is kept out of search results"),
                robots_meta.contains("noindex"),
                format!("robots: {robots_meta}"),
            ));
        }

        checks
    }

    async fn redirect(&mut self, from: &str, to: &str, check: &str) -> SiteCheckResult {
        let response = self.get(from).await;
        let location = response.as_ref().map(|r| r.header("location")).unwrap_or("");
        let target = parse_path_and_fragment(location);
        let status_ok = response.as_ref().is_some_and(|r| r.status == 301);

        result(
            check,
            status_ok && target == to,
            format!("{from} → {} {target}", describe(response.as_ref())),
        )
    }

    async fn www_redirect(&mut self) -> SiteCheckResult {
        let main = laravel::config().section::<ShopConfig>().canonical_url().to_owned();
        let www = main.replacen("://", "://www.", 1);
        let response = self.fetch(&format!("{www}/")).await;
        let location = response.as_ref().map(|r| r.header("location")).unwrap_or("");
        let status_ok = response.as_ref().is_some_and(|r| matches!(r.status, 301 | 308));

        result(
            "The www address redirects to the main address",
            status_ok && location.starts_with(&format!("{main}/")),
            format!("{www} → {} {location}", describe(response.as_ref())),
        )
    }

    async fn security_headers(&mut self) -> SiteCheckResult {
        let response = self.get("/").await;
        let missing: Vec<&str> = match &response {
            None => SECURITY_HEADERS.to_vec(),
            Some(resp) => SECURITY_HEADERS
                .iter()
                .copied()
                .filter(|h| resp.header(h).is_empty())
                .collect(),
        };

        result(
            "Security headers are sent",
            missing.is_empty(),
            if missing.is_empty() {
                "all present".to_owned()
            } else {
                format!("missing {}", missing.join(", "))
            },
        )
    }

    async fn sitemap(&mut self) -> SiteCheckResult {
        let index = self.get("/sitemap-index.xml").await;
        let pages = self.get("/sitemap-0.xml").await;

        let pages_body = pages.as_ref().map(|r| r.body.as_str()).unwrap_or("");
        let missing: Vec<&str> = PublicPages::INDEXABLE
            .iter()
            .copied()
            .filter(|path| !pages_body.contains(&format!("<loc>{}</loc>", PublicPages::sitemap_url(path))))
            .collect();

        let passed = index
            .as_ref()
            .is_some_and(|r| r.status == 200 && r.body.contains("sitemap-0.xml"))
            && pages.as_ref().is_some_and(|r| r.status == 200)
            && missing.is_empty();

        let detail = if missing.is_empty() {
            format!("index {}, pages {}", describe(index.as_ref()), describe(pages.as_ref()))
        } else {
            format!("missing {}", missing.join(", "))
        };

        result("The sitemap lists every page", passed, detail)
    }

    async fn robots(&mut self) -> SiteCheckResult {
        let body = self.get("/robots.txt").await.map(|r| r.body).unwrap_or_default();
        let sitemap = format!(
            "Sitemap: {}/sitemap-index.xml",
            laravel::config().section::<ShopConfig>().canonical_url()
        );

        result(
            "robots.txt points to the sitemap and keeps crawlers out of the admin",
            body.contains(&sitemap) && body.contains("Disallow: /admin"),
            sitemap,
        )
    }

    async fn live_feed(&mut self) -> SiteCheckResult {
        let response = self.get("/api/drop").await;
        let has_server_time = response
            .as_ref()
            .and_then(|r| serde_json::from_str::<serde_json::Value>(&r.body).ok())
            .and_then(|v| v.get("server_time").and_then(|st| st.as_str()).map(|_| ()))
            .is_some();

        result(
            "The live stock feed answers",
            response.as_ref().is_some_and(|r| r.status == 200) && has_server_time,
            describe(response.as_ref()),
        )
    }

    async fn health(&mut self) -> SiteCheckResult {
        let response = self.get("/up").await;
        result(
            "The health check passes",
            response.as_ref().is_some_and(|r| r.status == 200),
            describe(response.as_ref()),
        )
    }

    async fn get(&mut self, path: &str) -> Option<CachedResponse> {
        let base = self.base_url.trim_end_matches('/');
        self.fetch(&format!("{base}{path}")).await
    }

    async fn fetch(&mut self, url: &str) -> Option<CachedResponse> {
        if let Some(cached) = self.responses.get(url) {
            return cached.clone();
        }

        let fetched = client::get(url)
            .configure_transport(|t| t.redirect(reqwest::redirect::Policy::none()))
            .timeout(15.seconds())
            .header("user-agent", "FergusonLivestockSiteCheck/1.0")
            .await
            .ok()
            .map(CachedResponse::from_response);

        self.responses.insert(url.to_owned(), fetched.clone());
        fetched
    }
}

fn result(check: impl Into<String>, passed: bool, detail: impl Into<String>) -> SiteCheckResult {
    SiteCheckResult {
        check: check.into(),
        passed,
        detail: detail.into(),
    }
}

fn describe(response: Option<&CachedResponse>) -> String {
    match response {
        Some(r) => r.status.to_string(),
        None => "no answer".to_owned(),
    }
}

fn extract_attr(html: &str, prefix: &str) -> Option<String> {
    let start = html.find(prefix)? + prefix.len();
    let rest = &html[start..];
    let end = rest.find('"')?;
    Some(rest[..end].replace("&amp;", "&"))
}

fn parse_path_and_fragment(location: &str) -> String {
    if let Ok(parsed) = Url::parse(location) {
        let mut out = parsed.path().to_owned();
        if let Some(frag) = parsed.fragment() {
            out.push('#');
            out.push_str(frag);
        }
        return out;
    }

    location.to_owned()
}
