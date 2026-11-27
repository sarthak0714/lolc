//! Patch notes. Riot has no patch-notes API, so this reads the public
//! patch-notes tag page and the latest article, then splits it into
//! per-champion / per-item change blocks. Cached on disk per article.

use regex::Regex;

const SITE: &str = "https://www.leagueoflegends.com";
const TAG_PAGE: &str = "https://www.leagueoflegends.com/en-us/news/tags/patch-notes/";

#[derive(Clone, Debug, Default)]
pub struct PatchNotes {
    pub title: String,
    pub url: String,
    /// (heading, plain-text body) e.g. ("Annie", "Q - Disintegrate ...")
    pub changes: Vec<(String, String)>,
}

impl PatchNotes {
    pub fn find(&self, name: &str) -> Option<&str> {
        self.changes
            .iter()
            .find(|(h, _)| h.eq_ignore_ascii_case(name))
            .map(|(_, b)| b.as_str())
    }
}

fn fetch(agent: &ureq::Agent, url: &str) -> Result<String, String> {
    agent
        .get(url)
        .call()
        .map_err(|e| format!("{url}: {e}"))?
        .into_string()
        .map_err(|e| e.to_string())
}

pub fn load(agent: &ureq::Agent) -> Result<PatchNotes, String> {
    match load_online(agent) {
        Ok(n) => Ok(n),
        // Offline: newest cached article, if any.
        Err(e) => load_cached().ok_or(e),
    }
}

fn load_cached() -> Option<PatchNotes> {
    let re = Regex::new(r"patch-(\d+)-(\d+)-notes\.txt$").unwrap();
    let dir = crate::net::data_dir().join("patch");
    let (path, a, b) = std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .filter_map(|e| {
            let p = e.path();
            let name = p.file_name()?.to_str()?.to_string();
            let c = re.captures(&name)?;
            Some((p.clone(), c[1].parse::<u32>().ok()?, c[2].parse::<u32>().ok()?))
        })
        .max_by_key(|(_, a, b)| (*a, *b))?;
    let html = std::fs::read_to_string(&path).ok()?;
    let slug = path.file_stem()?.to_str()?.to_string();
    Some(PatchNotes {
        title: format!("Patch {a}.{b}"),
        url: format!("{SITE}/en-us/news/game-updates/{slug}/"),
        changes: parse_changes(&html),
    })
}

fn load_online(agent: &ureq::Agent) -> Result<PatchNotes, String> {
    let tag = fetch(agent, TAG_PAGE)?;
    let link_re = Regex::new(r#"/[a-z]{2}-[a-z]{2}/news/game-updates/[a-z0-9-]*patch-[0-9]+-[0-9]+-notes"#).unwrap();
    let path = link_re
        .find(&tag)
        .ok_or("no patch notes link found on tag page")?
        .as_str()
        .to_string();
    let url = format!("{SITE}{path}/");
    let slug = path.rsplit('/').next().unwrap_or("patch");
    let title = Regex::new(r"patch-(\d+)-(\d+)-notes")
        .unwrap()
        .captures(slug)
        .map(|c| format!("Patch {}.{}", &c[1], &c[2]))
        .unwrap_or_else(|| slug.to_string());

    let cache = crate::net::data_dir().join("patch").join(format!("{slug}.txt"));
    let html = match std::fs::read_to_string(&cache) {
        Ok(s) => s,
        Err(_) => {
            let s = fetch(agent, &url)?;
            let _ = std::fs::create_dir_all(cache.parent().unwrap());
            let _ = std::fs::write(&cache, &s);
            s
        }
    };

    Ok(PatchNotes { title, url, changes: parse_changes(&html) })
}

fn parse_changes(html: &str) -> Vec<(String, String)> {
    let h3 = Regex::new(r#"(?s)<h3 class="change-title"[^>]*>(.*?)</h3>"#).unwrap();
    let marks: Vec<_> = h3.captures_iter(html).map(|c| {
        let m = c.get(0).unwrap();
        (m.start(), m.end(), strip_tags(&c[1]))
    }).collect();

    let end_re = Regex::new(r"<h2[ >]").unwrap();
    let mut out = Vec::with_capacity(marks.len());
    for (i, (_, end, heading)) in marks.iter().enumerate() {
        let next = marks.get(i + 1).map_or(html.len(), |m| m.0);
        let mut body = &html[*end..next];
        if let Some(m) = end_re.find(body) {
            body = &body[..m.start()];
        }
        let text = html_to_text(body);
        if !heading.is_empty() && !text.is_empty() {
            out.push((heading.trim().to_string(), text));
        }
    }
    out
}

fn strip_tags(s: &str) -> String {
    let re = Regex::new(r"(?s)<[^>]*>").unwrap();
    decode(&re.replace_all(s, ""))
}

fn html_to_text(s: &str) -> String {
    let br = Regex::new(r"(?i)</(p|li|h4|div|blockquote)>|<br\s*/?>").unwrap();
    let li = Regex::new(r"(?i)<li[^>]*>").unwrap();
    let s = br.replace_all(s, "\n");
    let s = li.replace_all(&s, "• ");
    let s = strip_tags(&s);
    s.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join("\n")
}

fn decode(s: &str) -> String {
    s.replace("&amp;", "&")
        .replace("&#x27;", "'")
        .replace("&#39;", "'")
        .replace("&quot;", "\"")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&nbsp;", " ")
        .replace("\u{a0}", " ")
        // The UI font has no double arrow glyph.
        .replace('\u{21d2}', "->")
}
