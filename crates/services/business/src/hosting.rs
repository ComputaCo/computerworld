//! Static hosting and a registrar, as Netlify or Cloudflare Pages do it: a team creates a
//! site, gives it files (typed into the dashboard, or a GitHub repository's branch fetched
//! over the synthetic network), deploys, and the published deploy is served at
//! `<site>.<site_domain>` and at any domain the team registered and pointed at it.
//!
//! The provider answers for every name its wildcard DNS records send it (`*.netlify.app`,
//! `*.store`): the dashboard hosts are the app, every other host is a customer's site. A
//! deploy is immutable once built, so rolling back is publishing an older one.
//!
//! Element ids (the agent API): `new-site` (`new-site-name`, `new-site-team`,
//! `new-site-submit`), `site-<name>` links, `site-url`, `upload` (`upload-path`,
//! `upload-content`, `upload-submit`), `file-<n>` and `remove-<n>`, `repo` (`repo-url`,
//! `repo-branch`, `repo-submit`), `deploy` (`deploy-message`, `deploy-submit`), `deploy-<id>`
//! links, `publish-<id>`, `attach` (`attach-domain`, `attach-submit`), and on `/domains`
//! `register` (`register-domain`, `register-site`, `register-submit`).
use crate::kit::{self, area, field, field_hint, money, see_other, submitted, typed, Shell};
use cw_protocol::{HttpRequest, HttpResponse, PageTheme, Result, SimError};
use cw_sdk::{Service, ServiceContext, ServiceEffect, ServiceEffectResult, ServiceTransition};
use cw_service_common as web;
use cw_service_common::html::{button, div, el, form, hidden, link, span};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;

pub struct HostingService;

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct HostingState {
    pub brand: String,
    pub skin: String,
    pub theme: PageTheme,
    /// Hosts that answer with the dashboard; every other host is a site.
    pub dashboard: Vec<String>,
    /// Sites are served at `<name>.<site_domain>`.
    pub site_domain: String,
    pub registrar: Registrar,
    pub sites: BTreeMap<String, Site>,
    pub domains: BTreeMap<String, Domain>,
    pub next_deploy: u64,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Registrar {
    /// The top-level domains sold here, whose wildcard records point at this provider.
    pub tlds: Vec<String>,
    pub price_cents: u64,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Site {
    pub name: String,
    pub owner: String,
    /// Everyone who may manage the site, the owner first.
    pub team: Vec<String>,
    pub created: u64,
    /// A linked repository (`http://github.com/<owner>/<name>`) and its branch; empty for a
    /// site deployed from the files typed into the dashboard.
    pub repo: String,
    pub branch: String,
    /// The files the next manual deploy publishes.
    pub files: BTreeMap<String, String>,
    pub deploys: BTreeMap<String, Deploy>,
    /// The deploy being served; empty before the first one.
    pub published: String,
    pub domains: Vec<String>,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Deploy {
    pub id: String,
    pub number: u64,
    pub tick: u64,
    pub author: String,
    /// `upload` or `git`.
    pub source: String,
    pub commit: String,
    pub message: String,
    /// `building`, `ready` or `failed`.
    pub state: String,
    pub error: String,
    pub files: BTreeMap<String, String>,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Domain {
    pub name: String,
    pub owner: String,
    pub site: String,
    pub registered: u64,
    pub price_cents: u64,
}

const MAX_FILES: usize = 200;
const MAX_FILE_BYTES: usize = 256 * 1024;

fn valid_label(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 63
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        && !name.starts_with('-')
        && !name.ends_with('-')
}

/// `/a/b/` -> `a/b/index.html`; refuses `..` and absolute paths.
fn clean_path(path: &str) -> std::result::Result<String, String> {
    let p = path.trim().trim_start_matches('/');
    if p.is_empty() {
        return Err("a file needs a path, such as index.html".into());
    }
    if p.split('/')
        .any(|seg| seg.is_empty() || seg == "." || seg == "..")
        || p.contains('\\')
        || p.chars().any(char::is_whitespace)
    {
        return Err(format!("{path:?} is not a file path"));
    }
    Ok(p.to_owned())
}

pub fn media_type(path: &str) -> &'static str {
    match path
        .rsplit('.')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase()
        .as_str()
    {
        "html" | "htm" => "text/html; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "json" | "webmanifest" => "application/json",
        "svg" => "image/svg+xml",
        "xml" => "application/xml",
        "md" | "txt" => "text/plain; charset=utf-8",
        _ => "text/plain; charset=utf-8",
    }
}

impl HostingState {
    fn site(&self, name: &str) -> std::result::Result<&Site, String> {
        self.sites
            .get(name)
            .ok_or_else(|| format!("there is no site named {name}"))
    }
    fn managed(&mut self, name: &str, actor: &str) -> std::result::Result<&mut Site, String> {
        let site = self
            .sites
            .get_mut(name)
            .ok_or_else(|| format!("there is no site named {name}"))?;
        if !site.team.iter().any(|m| m == actor) {
            return Err(format!("{actor} is not on the team of {name}"));
        }
        Ok(site)
    }
    pub fn site_url(&self, name: &str) -> String {
        format!("https://{name}.{}", self.site_domain)
    }
    pub fn create_site(
        &mut self,
        actor: &str,
        name: &str,
        team: &str,
        tick: u64,
    ) -> std::result::Result<String, String> {
        let name = name.trim().to_ascii_lowercase();
        if !valid_label(&name) {
            return Err(format!(
                "{name:?} cannot be a site name: use lowercase letters, digits and hyphens"
            ));
        }
        if self.sites.contains_key(&name) {
            return Err(format!("the name {name} is taken"));
        }
        let mut members = vec![actor.to_owned()];
        for m in kit::list(team) {
            if !members.contains(&m) {
                members.push(m);
            }
        }
        self.sites.insert(
            name.clone(),
            Site {
                name: name.clone(),
                owner: actor.to_owned(),
                team: members,
                created: tick,
                branch: "main".into(),
                ..Site::default()
            },
        );
        Ok(name)
    }
    pub fn put_file(
        &mut self,
        actor: &str,
        site: &str,
        path: &str,
        content: &str,
    ) -> std::result::Result<String, String> {
        let path = clean_path(path)?;
        if content.len() > MAX_FILE_BYTES {
            return Err(format!("{path} is larger than {MAX_FILE_BYTES} bytes"));
        }
        let s = self.managed(site, actor)?;
        if !s.files.contains_key(&path) && s.files.len() >= MAX_FILES {
            return Err(format!("a site holds at most {MAX_FILES} files"));
        }
        // A textarea posts CRLF line ends; the file keeps the ones the author meant.
        s.files.insert(path.clone(), content.replace("\r\n", "\n"));
        Ok(path)
    }
    pub fn remove_file(
        &mut self,
        actor: &str,
        site: &str,
        path: &str,
    ) -> std::result::Result<(), String> {
        let s = self.managed(site, actor)?;
        s.files
            .remove(path)
            .map(|_| ())
            .ok_or_else(|| format!("{site} has no file {path}"))
    }
    pub fn link_repo(
        &mut self,
        actor: &str,
        site: &str,
        repo: &str,
        branch: &str,
    ) -> std::result::Result<(), String> {
        let repo = repo.trim().trim_end_matches('/').trim_end_matches(".git");
        if !repo.is_empty() {
            repo_api(repo, "main")?;
        }
        let s = self.managed(site, actor)?;
        s.repo = repo.to_owned();
        s.branch = match branch.trim() {
            "" => "main".into(),
            b => b.to_owned(),
        };
        Ok(())
    }
    fn take_deploy_id(&mut self) -> (String, u64) {
        self.next_deploy = self.next_deploy.max(1);
        let n = self.next_deploy;
        self.next_deploy += 1;
        (format!("dpl-{n}"), n)
    }
    /// From the dashboard's files: built at once. From a repository: `building` until the
    /// repository answers, which the returned request asks.
    pub fn deploy(
        &mut self,
        actor: &str,
        site: &str,
        message: &str,
        tick: u64,
    ) -> std::result::Result<(String, Option<HttpRequest>), String> {
        let (repo, branch, files) = {
            let s = self.managed(site, actor)?;
            (s.repo.clone(), s.branch.clone(), s.files.clone())
        };
        if repo.is_empty() && files.is_empty() {
            return Err("add a file or link a repository before deploying".into());
        }
        let (id, number) = self.take_deploy_id();
        let git = !repo.is_empty();
        let deploy = Deploy {
            id: id.clone(),
            number,
            tick,
            author: actor.to_owned(),
            source: if git { "git" } else { "upload" }.into(),
            message: message.trim().to_owned(),
            state: if git { "building" } else { "ready" }.into(),
            files: if git { BTreeMap::new() } else { files },
            ..Deploy::default()
        };
        let s = self.managed(site, actor)?;
        s.deploys.insert(id.clone(), deploy);
        if git {
            let request = HttpRequest::get(repo_api(&repo, &branch)?);
            return Ok((id, Some(request)));
        }
        s.published = id.clone();
        Ok((id, None))
    }
    /// What a repository answered for a `building` deploy.
    pub fn finish(&mut self, site: &str, id: &str, answer: std::result::Result<Value, String>) {
        let Some(s) = self.sites.get_mut(site) else {
            return;
        };
        let branch = s.branch.clone();
        let Some(d) = s.deploys.get_mut(id) else {
            return;
        };
        if d.state != "building" {
            return;
        }
        let built = answer.and_then(|repo| {
            let tip = repo["refs"][format!("refs/heads/{branch}")]
                .as_str()
                .ok_or_else(|| format!("the repository has no branch {branch}"))?
                .to_owned();
            let commit = &repo["objects"][&tip];
            let files: BTreeMap<String, String> =
                serde_json::from_value(commit["files"].clone())
                    .map_err(|_| format!("commit {tip} has no files"))?;
            Ok((
                tip,
                commit["message"].as_str().unwrap_or("").to_owned(),
                files,
            ))
        });
        match built {
            Ok((tip, message, files)) => {
                if files.is_empty() {
                    d.state = "failed".into();
                    d.error = "the branch has no files to publish".into();
                    return;
                }
                d.state = "ready".into();
                d.commit = tip;
                if d.message.is_empty() {
                    d.message = message.lines().next().unwrap_or("").to_owned();
                }
                d.files = files;
                s.published = id.to_owned();
            }
            Err(e) => {
                d.state = "failed".into();
                d.error = e;
            }
        }
    }
    pub fn publish(
        &mut self,
        actor: &str,
        site: &str,
        id: &str,
    ) -> std::result::Result<(), String> {
        let s = self.managed(site, actor)?;
        match s.deploys.get(id) {
            Some(d) if d.state == "ready" => {
                s.published = id.to_owned();
                Ok(())
            }
            Some(_) => Err(format!("deploy {id} is not ready")),
            None => Err(format!("{site} has no deploy {id}")),
        }
    }
    fn normalize_domain(&self, name: &str) -> std::result::Result<String, String> {
        let name = name
            .trim()
            .trim_end_matches('.')
            .trim_start_matches("https://")
            .trim_start_matches("http://")
            .trim_start_matches("www.")
            .to_ascii_lowercase();
        let (label, tld) = name
            .split_once('.')
            .ok_or_else(|| format!("{name:?} is not a domain name"))?;
        if !valid_label(label) || tld.contains('.') {
            return Err(format!(
                "{name:?} is not a domain name you can register here"
            ));
        }
        if !self.registrar.tlds.iter().any(|t| t == tld) {
            return Err(format!(
                ".{tld} domains are not sold here; try {}",
                self.registrar
                    .tlds
                    .iter()
                    .map(|t| format!(".{t}"))
                    .collect::<Vec<_>>()
                    .join(" or ")
            ));
        }
        Ok(name)
    }
    pub fn register(
        &mut self,
        actor: &str,
        name: &str,
        site: &str,
        tick: u64,
    ) -> std::result::Result<String, String> {
        let name = self.normalize_domain(name)?;
        if self.domains.contains_key(&name) {
            return Err(format!("{name} is already registered"));
        }
        let site = site.trim().to_ascii_lowercase();
        if !site.is_empty() {
            self.managed(&site, actor)?;
        }
        self.domains.insert(
            name.clone(),
            Domain {
                name: name.clone(),
                owner: actor.to_owned(),
                site: String::new(),
                registered: tick,
                price_cents: self.registrar.price_cents,
            },
        );
        if !site.is_empty() {
            self.attach(actor, &site, &name)?;
        }
        Ok(name)
    }
    /// Points a domain the actor registered at one of their sites, moving it off any other.
    pub fn attach(
        &mut self,
        actor: &str,
        site: &str,
        name: &str,
    ) -> std::result::Result<(), String> {
        let name = self.normalize_domain(name)?;
        let owner = self
            .domains
            .get(&name)
            .map(|d| d.owner.clone())
            .ok_or_else(|| format!("register {name} before pointing it at a site"))?;
        if owner != actor {
            return Err(format!("{name} belongs to someone else"));
        }
        self.managed(site, actor)?;
        for s in self.sites.values_mut() {
            s.domains.retain(|d| d != &name);
        }
        if let Some(s) = self.sites.get_mut(site) {
            s.domains.push(name.clone());
        }
        if let Some(d) = self.domains.get_mut(&name) {
            d.site = site.to_owned();
        }
        Ok(())
    }
    fn visible(&self, actor: &str) -> Vec<&Site> {
        self.sites
            .values()
            .filter(|s| s.team.iter().any(|m| m == actor))
            .collect()
    }
    /// Which site a host names, or why none.
    fn site_for_host(&self, host: &str) -> Lookup<'_> {
        let host = host.trim_start_matches("www.");
        if let Some(name) = host.strip_suffix(&format!(".{}", self.site_domain)) {
            return match self.sites.get(name) {
                Some(s) => Lookup::Site(s),
                None => Lookup::Missing,
            };
        }
        if let Some(d) = self.domains.get(host) {
            return match self.sites.get(&d.site) {
                Some(s) => Lookup::Site(s),
                None => Lookup::Parked(d),
            };
        }
        if self
            .registrar
            .tlds
            .iter()
            .any(|t| host.ends_with(&format!(".{t}")))
        {
            return Lookup::Available(host.to_owned());
        }
        Lookup::Missing
    }
}
enum Lookup<'a> {
    Site(&'a Site),
    Parked(&'a Domain),
    Available(String),
    Missing,
}

/// `http://github.com/northstar/website` -> the git API URL for its refs and objects.
fn repo_api(repo: &str, _branch: &str) -> std::result::Result<String, String> {
    let url = url::Url::parse(repo).map_err(|_| format!("{repo:?} is not a repository URL"))?;
    let parts: Vec<&str> = url.path().split('/').filter(|p| !p.is_empty()).collect();
    let [_, name] = parts.as_slice() else {
        return Err(format!(
            "{repo:?} is not a repository URL such as http://github.com/owner/name"
        ));
    };
    let host = url.host_str().unwrap_or_default();
    Ok(format!("{}://{host}/api/git/repos/{name}", url.scheme()))
}

/// The file a request path names in a deploy, by the rules static hosts share.
fn resolve<'a>(files: &'a BTreeMap<String, String>, path: &str) -> Option<(&'a str, &'a String)> {
    let p = path.trim_start_matches('/');
    let candidates = if p.is_empty() {
        vec!["index.html".to_owned()]
    } else if let Some(dir) = p.strip_suffix('/') {
        vec![format!("{dir}/index.html")]
    } else {
        vec![p.to_owned(), format!("{p}.html"), format!("{p}/index.html")]
    };
    candidates
        .into_iter()
        .find_map(|c| files.get_key_value(c.as_str()))
        .map(|(k, v)| (k.as_str(), v))
}

impl HostingService {
    fn shell<'a>(s: &'a HostingState, actor: &'a str) -> Shell<'a> {
        Shell(cw_service_common::desk::Shell {
            brand: &s.brand,
            mark: "◆",
            skin: &s.skin,
            theme: &s.theme,
            actor,
            nav: vec![
                ("nav-sites", "/".into(), "Sites"),
                ("nav-domains", "/domains".into(), "Domains"),
            ],
        })
    }
    fn serve(s: &HostingState, r: &HttpRequest, host: &str) -> Result<HttpResponse> {
        if !matches!(r.method.as_str(), "GET" | "HEAD") {
            return web::error(405, "a static site only answers GET");
        }
        let path = web::path(r);
        let notice = |status: u16, title: &str, text: String| -> HttpResponse {
            let body = format!(
                "<!DOCTYPE html>\n<html lang=\"en\"><head><meta charset=\"utf-8\"><title>{title}</title>\
                 <style>body {{ font-family: Arial, sans-serif; margin: 64px auto; max-width: 560px; color: #1f2933; }} \
                 h1 {{ font-size: 26px; }} p {{ color: #616e7c; }}</style></head>\
                 <body><h1 id=\"notice-title\">{title}</h1><p id=\"notice-text\">{}</p></body></html>\n",
                cw_service_common::html::escaped(&text)
            );
            typed(status, "text/html; charset=utf-8", body)
        };
        match s.site_for_host(host) {
            Lookup::Site(site) => {
                let Some(deploy) = site.deploys.get(&site.published) else {
                    return Ok(notice(
                        404,
                        "Site not deployed yet",
                        format!("{host} has no published deploy on {}.", s.brand),
                    ));
                };
                if let Some((name, body)) = resolve(&deploy.files, &path) {
                    return Ok(typed(200, media_type(name), body.as_bytes().to_vec()));
                }
                if let Some(body) = deploy.files.get("404.html") {
                    return Ok(typed(404, media_type("404.html"), body.as_bytes().to_vec()));
                }
                Ok(notice(
                    404,
                    "Page not found",
                    format!("{host} has no page at {path}."),
                ))
            }
            Lookup::Parked(d) => Ok(notice(
                200,
                &d.name,
                format!("{} is registered and not yet pointed at a site.", d.name),
            )),
            Lookup::Available(name) => Ok(notice(
                404,
                &format!("{name} is available"),
                format!(
                    "{name} is not registered. Register it on {} for {} a year.",
                    s.brand,
                    money(s.registrar.price_cents)
                ),
            )),
            Lookup::Missing => Ok(notice(
                404,
                "Site not found",
                format!("No site is served at {host}."),
            )),
        }
    }

    fn sites_page(s: &HostingState, actor: &str) -> Result<HttpResponse> {
        let mine = s.visible(actor);
        let list = if mine.is_empty() {
            el("p")
                .id("sites-empty")
                .class("empty")
                .text("No sites yet.")
        } else {
            el("ul").id("sites").class("list").each(mine, |site| {
                let live = site.deploys.get(&site.published);
                el("li")
                    .child(
                        div("")
                            .child(
                                link(
                                    &format!("site-{}", site.name),
                                    format!("/sites/{}", site.name),
                                    site.name.as_str(),
                                )
                                .class("big-link"),
                            )
                            .child(el("p").class("muted").text(format!(
                                "{}.{}{}",
                                site.name,
                                s.site_domain,
                                if site.domains.is_empty() {
                                    String::new()
                                } else {
                                    format!(" · {}", site.domains.join(", "))
                                }
                            ))),
                    )
                    .child(match live {
                        Some(d) => span("badge good").text(format!("Published {}", d.id)),
                        None => span("badge").text("Not deployed"),
                    })
            })
        };
        Self::shell(s, actor).page(
            "Sites",
            "nav-sites",
            vec![
                div("head").child(div("").child(el("h1").id("title").text("Sites")).child(
                    el("p").class("sub").text(format!(
                        "Every site is live at https://<name>.{} as soon as it is deployed.",
                        s.site_domain
                    )),
                )),
                div("cols")
                    .child(div("card").child(el("h2").text("Your sites")).child(list))
                    .child(
                        div("card").child(el("h2").text("Add new site")).child(
                            form("new-site", "/sites", "post")
                                .child(field_hint(
                                    "new-site-name",
                                    "name",
                                    "Site name",
                                    "",
                                    &format!(
                                        "Lowercase letters, digits and hyphens: <name>.{}",
                                        s.site_domain
                                    ),
                                ))
                                .child(field_hint(
                                    "new-site-team",
                                    "team",
                                    "Team members",
                                    "",
                                    "Usernames, separated by commas",
                                ))
                                .child(button("new-site-submit", "Create site")),
                        ),
                    ),
            ],
        )
    }

    fn site_page(s: &HostingState, actor: &str, name: &str) -> Result<HttpResponse> {
        let shell = Self::shell(s, actor);
        let site = match s.site(name) {
            Ok(site) if site.team.iter().any(|m| m == actor) => site,
            _ => {
                let mut r =
                    shell.refused(&format!("There is no site named {name} on your team."), "/")?;
                r.status = 404;
                return Ok(r);
            }
        };
        let live = site.deploys.get(&site.published);
        let url = s.site_url(&site.name);
        let overview = div("card")
            .id("overview")
            .child(el("h2").text("Production"))
            .child(el("p").child(link("site-url", url.as_str(), url.as_str()).class("big-link")))
            .child(el("p").id("site-status").class("muted").text(match live {
                Some(d) => format!(
                    "Published deploy {} by {}{}",
                    d.id,
                    d.author,
                    if d.message.is_empty() {
                        String::new()
                    } else {
                        format!(": {}", d.message)
                    }
                ),
                None => "Nothing is published yet.".into(),
            }))
            .child(
                el("p")
                    .id("site-team")
                    .class("muted")
                    .text(format!("Team: {}", site.team.join(", "))),
            )
            .child(
                el("ul")
                    .id("site-domains")
                    .class("list")
                    .each(&site.domains, |d| {
                        el("li").child(link(
                            &format!("domain-{}", kit::slug(d)),
                            format!("https://{d}"),
                            d.as_str(),
                        ))
                    }),
            );
        let deploy_card = div("card").child(el("h2").text("Deploy")).child(
            form("deploy", format!("/sites/{}/deploys", site.name), "post")
                .child(el("p").class("muted").text(if site.repo.is_empty() {
                    format!("Publishes the {} file(s) below.", site.files.len())
                } else {
                    format!("Builds {} at branch {}.", site.repo, site.branch)
                }))
                .child(field("deploy-message", "message", "Deploy message", ""))
                .child(button("deploy-submit", "Deploy site")),
        );
        let repo_card = div("card").child(el("h2").text("Repository")).child(
            form("repo", format!("/sites/{}/repo", site.name), "post")
                .child(field_hint(
                    "repo-url",
                    "repo",
                    "Repository URL",
                    &site.repo,
                    "Such as http://github.com/owner/name. Leave empty to deploy uploaded files.",
                ))
                .child(field(
                    "repo-branch",
                    "branch",
                    "Production branch",
                    &site.branch,
                ))
                .child(button("repo-submit", "Save repository").class("quiet")),
        );
        let files: Vec<(&String, &String)> = site.files.iter().collect();
        let files_card = div("card")
            .id("files")
            .child(el("h2").text("Files"))
            .child(if files.is_empty() {
                el("p")
                    .id("files-empty")
                    .class("empty")
                    .text("No files uploaded.")
            } else {
                el("ul")
                    .class("list")
                    .each(files.iter().enumerate(), |(i, (path, body))| {
                        el("li")
                            .child(
                                span("mono")
                                    .id(format!("file-{i}"))
                                    .text(format!("{path} · {} bytes", body.len())),
                            )
                            .child(
                                form(
                                    &format!("remove-form-{i}"),
                                    format!("/sites/{}/files/delete", site.name),
                                    "post",
                                )
                                .class("inline")
                                .child(hidden("path", path))
                                .child(button(&format!("remove-{i}"), "Remove").class("quiet")),
                            )
                    })
            })
            .child(
                form("upload", format!("/sites/{}/files", site.name), "post")
                    .child(field("upload-path", "path", "File path", "index.html"))
                    .child(area("upload-content", "content", "Contents", "", 12))
                    .child(button("upload-submit", "Save file")),
            );
        let mut deploys: Vec<&Deploy> = site.deploys.values().collect();
        deploys.sort_by_key(|d| std::cmp::Reverse(d.number));
        let deploys_card = div("card")
            .id("deploys")
            .child(el("h2").text("Deploys"))
            .child(if deploys.is_empty() {
                el("p")
                    .id("deploys-empty")
                    .class("empty")
                    .text("No deploys yet.")
            } else {
                el("ul").class("list").each(deploys, |d| {
                    let badge = match d.state.as_str() {
                        "ready" if d.id == site.published => span("badge good").text("Published"),
                        "ready" => span("badge").text("Ready"),
                        "building" => span("badge warn").text("Building"),
                        _ => span("badge bad").text("Failed"),
                    };
                    el("li")
                        .child(
                            div("")
                                .child(link(
                                    &format!("deploy-{}", d.id),
                                    format!("/sites/{}/deploys/{}", site.name, d.id),
                                    format!(
                                        "{} · {}",
                                        d.id,
                                        if d.message.is_empty() {
                                            "No message"
                                        } else {
                                            &d.message
                                        }
                                    ),
                                ))
                                .child(el("p").class("muted").text(format!(
                                    "{} by {}{}",
                                    if d.source == "git" {
                                        "From Git"
                                    } else {
                                        "Manual deploy"
                                    },
                                    d.author,
                                    if d.commit.is_empty() {
                                        String::new()
                                    } else {
                                        format!(" at {}", &d.commit[..d.commit.len().min(7)])
                                    }
                                ))),
                        )
                        .child(badge)
                })
            });
        let attach_card = div("card").child(el("h2").text("Custom domain")).child(
            form("attach", format!("/sites/{}/domains", site.name), "post")
                .child(field_hint(
                    "attach-domain",
                    "domain",
                    "Domain",
                    "",
                    "A domain you registered on the Domains page",
                ))
                .child(button("attach-submit", "Add domain").class("quiet")),
        );
        shell.page(
            &site.name,
            "nav-sites",
            vec![
                div("head").child(
                    div("")
                        .child(el("h1").id("title").text(site.name.as_str()))
                        .child(
                            el("p")
                                .class("sub")
                                .text(format!("Owned by {}", site.owner)),
                        ),
                ),
                div("cols")
                    .child(
                        div("")
                            .child(overview)
                            .child(files_card)
                            .child(deploys_card),
                    )
                    .child(
                        div("")
                            .child(deploy_card)
                            .child(repo_card)
                            .child(attach_card),
                    ),
            ],
        )
    }

    fn deploy_page(s: &HostingState, actor: &str, name: &str, id: &str) -> Result<HttpResponse> {
        let shell = Self::shell(s, actor);
        let Some(d) = s
            .sites
            .get(name)
            .filter(|site| site.team.iter().any(|m| m == actor))
            .and_then(|site| site.deploys.get(id))
        else {
            let mut r = shell.refused(&format!("{name} has no deploy {id}."), "/")?;
            r.status = 404;
            return Ok(r);
        };
        let published = s.sites[name].published == d.id;
        let state = match (d.state.as_str(), published) {
            ("ready", true) => "Published",
            ("ready", false) => "Ready",
            ("building", _) => "Building",
            _ => "Failed",
        };
        let page = shell.page(
            &format!("Deploy {}", d.id),
            "nav-sites",
            vec![
                div("head").child(
                    div("")
                        .child(
                            el("h1")
                                .id("title")
                                .text(format!("Deploy {} · {state}", d.id)),
                        )
                        .child(el("p").class("sub").child(link(
                            "back",
                            format!("/sites/{name}"),
                            format!("Back to {name}"),
                        ))),
                ),
                div("card")
                    .id("deploy-summary")
                    .child(el("p").id("deploy-state").text(format!("State: {state}")))
                    .child(el("p").id("deploy-source").text(if d.source == "git" {
                        format!(
                            "Built from Git{}",
                            if d.commit.is_empty() {
                                String::new()
                            } else {
                                format!(" commit {}", d.commit)
                            }
                        )
                    } else {
                        "Uploaded through the dashboard".into()
                    }))
                    .when(!d.error.is_empty(), |n| {
                        n.child(
                            el("p")
                                .id("deploy-error")
                                .class("muted")
                                .text(d.error.as_str()),
                        )
                    })
                    .when(d.state == "ready", |n| {
                        n.child(el("p").child(link(
                            "deploy-url",
                            s.site_url(name),
                            s.site_url(name),
                        )))
                    })
                    .when(d.state == "ready" && !published, |n| {
                        n.child(
                            form(
                                &format!("publish-form-{}", d.id),
                                format!("/sites/{name}/deploys/{}/publish", d.id),
                                "post",
                            )
                            .child(button(&format!("publish-{}", d.id), "Publish deploy")),
                        )
                    }),
                div("card")
                    .id("deploy-files")
                    .child(el("h2").text(format!("{} file(s)", d.files.len())))
                    .child(el("ul").class("list").each(&d.files, |(path, body)| {
                        el("li").child(span("mono").text(format!("{path} · {} bytes", body.len())))
                    })),
            ],
        )?;
        Ok(if d.state == "building" {
            kit::refreshing(page, 1, &format!("/sites/{name}/deploys/{}", d.id))
        } else {
            page
        })
    }

    fn domains_page(s: &HostingState, actor: &str) -> Result<HttpResponse> {
        let mine: Vec<&Domain> = s.domains.values().filter(|d| d.owner == actor).collect();
        let tlds = s
            .registrar
            .tlds
            .iter()
            .map(|t| format!(".{t}"))
            .collect::<Vec<_>>()
            .join(", ");
        Self::shell(s, actor).page(
            "Domains",
            "nav-domains",
            vec![
                div("head").child(
                    div("")
                        .child(el("h1").id("title").text("Domains"))
                        .child(el("p").class("sub").text(format!(
                            "Register {tlds} domains for {} a year; they point at your site as soon as you choose one.",
                            money(s.registrar.price_cents)
                        ))),
                ),
                div("cols")
                    .child(div("card").child(el("h2").text("Your domains")).child(if mine.is_empty() {
                        el("p").id("domains-empty").class("empty").text("No domains yet.")
                    } else {
                        el("table").id("domains").child(
                            el("tr")
                                .child(el("th").text("Domain"))
                                .child(el("th").text("Site"))
                                .child(el("th").class("num").text("Paid")),
                        )
                        .each(mine, |d| {
                            el("tr")
                                .child(el("td").child(link(&format!("domain-{}", kit::slug(&d.name)), format!("https://{}", d.name), d.name.as_str())))
                                .child(el("td").text(if d.site.is_empty() { "Not pointed" } else { &d.site }))
                                .child(el("td").class("num").text(money(d.price_cents)))
                        })
                    }))
                    .child(
                        div("card").child(el("h2").text("Register a domain")).child(
                            form("register", "/domains", "post")
                                .child(field_hint("register-domain", "domain", "Domain", "", &format!("Such as brightloop{}", s.registrar.tlds.first().map(|t| format!(".{t}")).unwrap_or_default())))
                                .child(field_hint("register-site", "site", "Point it at site", "", "Optional: one of your sites"))
                                .child(button("register-submit", format!("Register for {}", money(s.registrar.price_cents)))),
                        ),
                    ),
            ],
        )
    }
}

fn parse_token(token: &str) -> Option<(&str, &str)> {
    let rest = token.strip_prefix("deploy:")?;
    rest.split_once(':')
}

impl Service for HostingService {
    fn kind(&self) -> &str {
        "hosting"
    }
    fn initialize(&self, initial: Value, _: &ServiceContext) -> Result<Value> {
        let gated = web::shape(
            initial,
            &["theme", "registrar", "sites", "domains"],
            &["dashboard"],
        )?;
        web::theme(&gated)?;
        let mut s: HostingState = web::load(&gated)?;
        if s.brand.is_empty() {
            s.brand = "Hosting".into();
        }
        if s.site_domain.is_empty() {
            s.site_domain = "pages.example".into();
        }
        if s.skin.is_empty() {
            s.skin = kit::slug(&s.brand);
        }
        for name in s.sites.keys() {
            if !valid_label(name) {
                return Err(SimError::invalid(format!(
                    "site name {name:?} is not a DNS label"
                )));
            }
        }
        s.next_deploy = s.next_deploy.max(
            s.sites
                .values()
                .flat_map(|site| site.deploys.values().map(|d| d.number + 1))
                .max()
                .unwrap_or(1),
        );
        Ok(serde_json::to_value(s)?)
    }
    fn handle(
        &self,
        state: &mut Value,
        c: &ServiceContext,
        r: &HttpRequest,
    ) -> Result<HttpResponse> {
        Ok(self.handle_with_effects(state, c, r)?.response)
    }
    fn handle_with_effects(
        &self,
        state: &mut Value,
        c: &ServiceContext,
        r: &HttpRequest,
    ) -> Result<ServiceTransition> {
        let done = |response: HttpResponse| {
            Ok(ServiceTransition {
                response,
                effects: vec![],
            })
        };
        let mut s: HostingState = web::load(state)?;
        let host = kit::host(r);
        let dashboard = s.dashboard.is_empty() || s.dashboard.iter().any(|d| d == &host);
        if !dashboard {
            return done(Self::serve(&s, r, &host)?);
        }
        let path = web::path(r);
        let parts: Vec<&str> = path.trim_matches('/').split('/').collect();
        let actor = c.actor.as_str();
        if r.method == "GET" {
            return done(match parts.as_slice() {
                [""] | ["sites"] => Self::sites_page(&s, actor)?,
                ["sites", name] => Self::site_page(&s, actor, name)?,
                ["sites", name, "deploys", id] => Self::deploy_page(&s, actor, name, id)?,
                ["domains"] => Self::domains_page(&s, actor)?,
                ["api", "sites"] => HttpResponse::json(200, &s.visible(actor))?,
                ["api", "domains"] => HttpResponse::json(200, &s.domains)?,
                _ => web::error(404, "route not found")?,
            });
        }
        if r.method != "POST" {
            return done(web::error(405, "method not allowed")?);
        }
        let b = web::body(r)?;
        let text = |k: &str| web::text(&b, k);
        let mut effects = vec![];
        let outcome: std::result::Result<(Value, String), String> = match parts.as_slice() {
            ["sites"] => s
                .create_site(actor, &text("name"), &text("team"), c.tick)
                .map(|name| (json!({"site": name}), format!("/sites/{name}"))),
            ["sites", name, "files"] => s
                .put_file(actor, name, &text("path"), &text("content"))
                .map(|path| (json!({"path": path}), format!("/sites/{name}"))),
            ["sites", name, "files", "delete"] => s
                .remove_file(actor, name, &text("path"))
                .map(|()| (json!({"removed": text("path")}), format!("/sites/{name}"))),
            ["sites", name, "repo"] => s
                .link_repo(actor, name, &text("repo"), &text("branch"))
                .map(|()| (json!({"repo": text("repo")}), format!("/sites/{name}"))),
            ["sites", name, "deploys"] => {
                s.deploy(actor, name, &text("message"), c.tick)
                    .map(|(id, fetch)| {
                        if let Some(request) = fetch {
                            effects.push(ServiceEffect::Http {
                                request,
                                reply_token: format!("deploy:{name}:{id}"),
                            });
                        }
                        (json!({"deploy": id}), format!("/sites/{name}/deploys/{id}"))
                    })
            }
            ["sites", name, "deploys", id, "publish"] => s
                .publish(actor, name, id)
                .map(|()| (json!({"published": id}), format!("/sites/{name}"))),
            ["sites", name, "domains"] => s
                .attach(actor, name, &text("domain"))
                .map(|()| (json!({"domain": text("domain")}), format!("/sites/{name}"))),
            ["domains"] => s
                .register(actor, &text("domain"), &text("site"), c.tick)
                .map(|d| (json!({"domain": d}), "/domains".into())),
            _ => return done(web::error(404, "route not found")?),
        };
        let back = if path.starts_with("/sites/") {
            format!("/sites/{}", parts.get(1).unwrap_or(&""))
        } else {
            path.clone()
        };
        let (value, next) = match outcome {
            Ok(v) => v,
            Err(e) => return done(kit::refuse(&Self::shell(&s, actor), r, &e, &back)?),
        };
        web::save(state, &s)?;
        let response = if submitted(r) {
            see_other(&next)
        } else {
            HttpResponse::json(200, &value)?
        };
        Ok(ServiceTransition { response, effects })
    }
    fn on_effect(
        &self,
        state: &mut Value,
        _c: &ServiceContext,
        token: &str,
        result: &ServiceEffectResult,
    ) -> Result<Vec<ServiceEffect>> {
        let Some((site, id)) = parse_token(token) else {
            return Ok(vec![]);
        };
        let mut s: HostingState = web::load(state)?;
        let answer = match result {
            ServiceEffectResult::Http {
                result: Ok(response),
            } if response.status == 200 => serde_json::from_slice::<Value>(&response.body)
                .map_err(|_| "the repository answered with something other than JSON".to_owned()),
            ServiceEffectResult::Http {
                result: Ok(response),
            } => Err(format!(
                "the repository answered {}{}",
                response.status,
                serde_json::from_slice::<Value>(&response.body)
                    .ok()
                    .and_then(|v| v["error"].as_str().map(|e| format!(": {e}")))
                    .unwrap_or_default()
            )),
            ServiceEffectResult::Http { result: Err(e) } => Err(format!(
                "the repository could not be reached: {}",
                e.message
            )),
            ServiceEffectResult::Timer { .. } => return Ok(vec![]),
        };
        s.finish(site, id, answer);
        web::save(state, &s)?;
        Ok(vec![])
    }
}
