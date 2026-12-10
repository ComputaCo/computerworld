//! The jurisdiction's offices driven the way the kernel drives them, with the seeds the
//! internet ships: form posts as a browser sends them, requests between offices routed by
//! host, letters posted to the mailbox, and timers fired in world-clock order. Business
//! days, deadlines, late fees, notices, dissolution and inspections are all checked by
//! letting the clock run.
use cw_protocol::{HttpRequest, HttpResponse, ServiceDefinition};
use cw_sdk::{Service, ServiceContext, ServiceEffect, ServiceEffectResult};
use cw_service_gov::cal::{self, DAY, HOUR};
use cw_service_gov::{AgencyService, PostalService};
use serde_json::{json, Value};
use std::collections::BTreeMap;

const SEEDS: [(&str, &str); 5] = [
    (
        "gov-post",
        include_str!("../../../../core/worlds/internet/services/gov-post/service.json"),
    ),
    (
        "gov-frs",
        include_str!("../../../../core/worlds/internet/services/gov-frs/service.json"),
    ),
    (
        "gov-arden-sos",
        include_str!("../../../../core/worlds/internet/services/gov-arden-sos/service.json"),
    ),
    (
        "gov-arden-revenue",
        include_str!("../../../../core/worlds/internet/services/gov-arden-revenue/service.json"),
    ),
    (
        "gov-portlinden",
        include_str!("../../../../core/worlds/internet/services/gov-portlinden/service.json"),
    ),
];

struct Timer {
    at: u64,
    seq: u64,
    service: String,
    token: String,
}

/// A small stand-in for the kernel: each office's state, its domains, and the timers.
struct Gov {
    states: BTreeMap<String, Value>,
    hosts: BTreeMap<String, String>,
    timers: Vec<Timer>,
    seq: u64,
    tick: u64,
}
fn service(id: &str) -> Box<dyn Service> {
    if id == "gov-post" {
        Box::new(PostalService)
    } else {
        Box::new(AgencyService)
    }
}
fn ctx(actor: &str, source: &str, tick: u64, id: &str) -> ServiceContext {
    ServiceContext {
        actor: actor.into(),
        source: source.into(),
        tick,
        seed: 7,
        instance: id.into(),
    }
}
fn form(url: &str, fields: &[(&str, &str)]) -> HttpRequest {
    let mut r = HttpRequest::get(url);
    r.method = "POST".into();
    r.headers.insert(
        "content-type".into(),
        "application/x-www-form-urlencoded".into(),
    );
    r.body = url::form_urlencoded::Serializer::new(String::new())
        .extend_pairs(fields)
        .finish()
        .into_bytes();
    r
}
fn body(r: &HttpResponse) -> String {
    String::from_utf8(r.body.clone()).unwrap()
}

const RESIDENTS: &str = r#"{
  "ada": {"name": "Ada Okafor", "dob": "1988-04-12", "ssn": "512-44-1234", "address": "14 Quarry Lane, Port Linden, AN 97302", "zip": "97302"},
  "ben": {"name": "Ben Salas", "dob": "1979-11-03", "ssn": "431-22-9876", "address": "88 Mill Street, Port Linden, AN 97301", "zip": "97301"}
}"#;

impl Gov {
    fn new() -> Self {
        let mut defs: Vec<ServiceDefinition> = SEEDS
            .iter()
            .map(|(_, s)| {
                let mut v: Value = serde_json::from_str(s).unwrap();
                v.as_object_mut().unwrap().remove("place");
                serde_json::from_value(v).unwrap()
            })
            .collect();
        defs[0].initial_state["residents"] = serde_json::from_str(RESIDENTS).unwrap();
        let mut states = BTreeMap::new();
        let mut hosts = BTreeMap::new();
        for d in &defs {
            let s = service(&d.id)
                .initialize_in(d.initial_state.clone(), &ctx("", "", 0, &d.id), &defs)
                .unwrap();
            states.insert(d.id.clone(), s);
            for h in &d.domains {
                hosts.insert(h.clone(), d.id.clone());
            }
        }
        Gov {
            states,
            hosts,
            timers: vec![],
            seq: 0,
            tick: 0,
        }
    }
    fn id_of(&self, url: &str) -> String {
        let host = url::Url::parse(url).unwrap().host_str().unwrap().to_owned();
        self.hosts[&host].clone()
    }
    /// One request from a person's machine, and every effect it sets off that is due now.
    fn send(&mut self, actor: &str, request: HttpRequest) -> HttpResponse {
        let id = self.id_of(&request.url);
        let mut state = self.states.remove(&id).unwrap();
        let t = service(&id)
            .handle_with_effects(
                &mut state,
                &ctx(actor, &format!("{actor}-pc"), self.tick, &id),
                &request,
            )
            .unwrap();
        self.states.insert(id.clone(), state);
        self.effects(&id, actor, t.effects);
        t.response
    }
    fn effects(&mut self, from: &str, actor: &str, effects: Vec<ServiceEffect>) {
        for e in effects {
            match e {
                ServiceEffect::Http {
                    request,
                    reply_token,
                } => {
                    let to = self.id_of(&request.url);
                    let mut state = self.states.remove(&to).unwrap();
                    let result = service(&to)
                        .handle_with_effects(
                            &mut state,
                            &ctx(actor, from, self.tick, &to),
                            &request,
                        )
                        .map(|t| t.response);
                    self.states.insert(to, state);
                    self.callback(
                        from,
                        actor,
                        &reply_token,
                        ServiceEffectResult::Http { result },
                    );
                }
                ServiceEffect::Schedule {
                    delay_us, token, ..
                } => {
                    self.seq += 1;
                    self.timers.push(Timer {
                        at: self.tick + delay_us,
                        seq: self.seq,
                        service: from.into(),
                        token,
                    });
                }
                // No agency makes a request as itself.
                ServiceEffect::Emit { .. } | ServiceEffect::HttpAsService { .. } => {}
            }
        }
    }
    fn callback(&mut self, id: &str, actor: &str, token: &str, result: ServiceEffectResult) {
        let mut state = self.states.remove(id).unwrap();
        let more = service(id)
            .on_effect(&mut state, &ctx(actor, id, self.tick, id), token, &result)
            .unwrap();
        self.states.insert(id.into(), state);
        self.effects(id, actor, more);
    }
    /// Lets world time pass, firing timers in order.
    fn advance(&mut self, us: u64) {
        let end = self.tick + us;
        loop {
            self.timers.sort_by_key(|t| (t.at, t.seq));
            if self.timers.first().is_none_or(|t| t.at > end) {
                break;
            }
            let t = self.timers.remove(0);
            self.tick = t.at;
            self.callback(
                &t.service,
                "system",
                &t.token,
                ServiceEffectResult::Timer { data: json!({}) },
            );
        }
        self.tick = end;
    }
    fn get(&mut self, actor: &str, url: &str) -> HttpResponse {
        self.send(actor, HttpRequest::get(url))
    }
    /// A page as the browser gets it: strict HTML.
    fn page(&mut self, actor: &str, url: &str) -> String {
        let r = self.get(actor, url);
        assert_eq!(r.status, 200, "{url}: {}", body(&r));
        let html = body(&r);
        cw_service_common::html::validate_strict(&html).unwrap_or_else(|e| panic!("{url}: {e}"));
        html
    }
    /// A form post that must land somewhere (303); returns where.
    fn post(&mut self, actor: &str, url: &str, fields: &[(&str, &str)]) -> String {
        let r = self.send(actor, form(url, fields));
        assert_eq!(r.status, 303, "{url}: {}", body(&r));
        r.header("location").unwrap().to_owned()
    }
    /// A form post the office turns down: the page and its message.
    fn refused(&mut self, actor: &str, url: &str, fields: &[(&str, &str)]) -> String {
        let r = self.send(actor, form(url, fields));
        assert!(r.status == 400 || r.status == 200, "{url}: {}", r.status);
        let html = body(&r);
        cw_service_common::html::validate_strict(&html).unwrap();
        html
    }
    fn state(&self, id: &str) -> &Value {
        &self.states[id]
    }
    #[allow(clippy::too_many_arguments)]
    fn open_account(
        &mut self,
        actor: &str,
        host: &str,
        name: &str,
        dob: &str,
        ssn: &str,
        address: &str,
        zip: &str,
    ) {
        let to = self.post(
            actor,
            &format!("http://{host}/account"),
            &[
                ("name", name),
                ("dob", dob),
                ("ssn", ssn),
                ("address", address),
                ("zip", zip),
                ("email", &format!("{actor}@example.com")),
            ],
        );
        assert_eq!(to, "/account");
    }
    /// Starts a program and fills every page, returning the case id.
    fn apply(
        &mut self,
        actor: &str,
        host: &str,
        program: &str,
        pages: &[&[(&str, &str)]],
    ) -> String {
        let first = self.post(
            actor,
            &format!("http://{host}/services/{program}/start"),
            &[],
        );
        let case = first.split('/').nth(2).unwrap().to_owned();
        for (i, fields) in pages.iter().enumerate() {
            self.page(actor, &format!("http://{host}/cases/{case}/page/{}", i + 1));
            self.post(
                actor,
                &format!("http://{host}/cases/{case}/page/{}", i + 1),
                fields,
            );
        }
        case
    }
    fn case(&self, id: &str, case: &str) -> Value {
        self.state(id)["cases"][case].clone()
    }
}

const LLC_PAGES: [&[(&str, &str)]; 4] = [
    &[("entity_name", "Quarry Lane Goods LLC")],
    &[("principal_address", "14 Quarry Lane, Port Linden, AN 97302")],
    &[
        ("agent_name", "Ada Okafor"),
        ("agent_address", "PO Box 77, Port Linden, AN 97302"),
        ("agent_consent", "yes"),
    ],
    &[
        ("management", "member-managed"),
        ("organizer", "Ada Okafor"),
        ("notice_email", "ada@example.com"),
    ],
];
const CARD: [(&str, &str); 5] = [
    ("method", "card"),
    ("name", "Ada Okafor"),
    ("card", "4242 4242 4242 4242"),
    ("expiry", "08/29"),
    ("cvc", "123"),
];

/// Ada forms an LLC (one correction on the way), gets its EIN, licenses it for sales tax
/// and authorises Ben, who files the first return; every record and letter is read back.
fn founder(g: &mut Gov) -> (String, String, String) {
    let sos = "sos.arden.gov.example";
    g.page("ada", &format!("http://{sos}/"));
    g.open_account(
        "ada",
        sos,
        "Ada Okafor",
        "04/12/1988",
        "512441234",
        "14 Quarry Lane, Port Linden, AN 97302",
        "97302",
    );
    assert_eq!(
        g.state("gov-arden-sos")["accounts"]["ada"]["verified"],
        true
    );
    let html = g.page(
        "ada",
        &format!("http://{sos}/name-check?name=Quarry+Lane+Goods"),
    );
    assert!(html.contains("Available."), "{html}");

    // A first page left blank comes back with its error and keeps nothing.
    let first = g.post("ada", &format!("http://{sos}/services/llc/start"), &[]);
    let draft = first.split('/').nth(2).unwrap().to_owned();
    let html = g.refused(
        "ada",
        &format!("http://{sos}/cases/{draft}/page/1"),
        &[("entity_name", "Quarry Lane Goods")],
    );
    assert!(html.contains("must end with LLC"), "{html}");

    let case = g.apply("ada", sos, "llc", &LLC_PAGES);
    g.page("ada", &format!("http://{sos}/cases/{case}/review"));
    let html = g.refused(
        "ada",
        &format!("http://{sos}/cases/{case}/review"),
        &[("signature", "A. Okafor")],
    );
    assert!(html.contains("exactly as it is on your account"), "{html}");
    assert_eq!(
        g.post(
            "ada",
            &format!("http://{sos}/cases/{case}/review"),
            &[("signature", "Ada Okafor")]
        ),
        format!("/cases/{case}/pay")
    );
    g.page("ada", &format!("http://{sos}/cases/{case}/pay"));
    let declined = [
        ("method", "card"),
        ("name", "Ada Okafor"),
        ("card", "4000 0000 0000 0002"),
        ("expiry", "08/29"),
        ("cvc", "123"),
    ];
    assert!(g
        .refused("ada", &format!("http://{sos}/cases/{case}/pay"), &declined)
        .contains("declined"));
    g.post("ada", &format!("http://{sos}/cases/{case}/pay"), &CARD);
    // Reviewed online at once: the P.O. box agent address comes back as a correction.
    let c = g.case("gov-arden-sos", &case);
    assert_eq!(c["status"], "corrections_required", "{c}");
    assert!(
        c["reasons"][0]
            .as_str()
            .unwrap()
            .contains("post office box"),
        "{c}"
    );
    assert_eq!(c["paid_cents"], 10000);
    let html = g.page("ada", &format!("http://{sos}/cases/{case}"));
    assert!(html.contains("id=\"resubmit-submit\""), "{html}");
    g.post(
        "ada",
        &format!("http://{sos}/cases/{case}/page/3"),
        &[
            ("agent_name", "Ada Okafor"),
            ("agent_address", "14 Quarry Lane, Port Linden, AN 97302"),
            ("agent_consent", "Yes"),
        ],
    );
    g.post("ada", &format!("http://{sos}/cases/{case}/resubmit"), &[]);
    let c = g.case("gov-arden-sos", &case);
    assert_eq!(c["status"], "approved", "{c}");
    let entity = c["issued"].as_str().unwrap().to_owned();
    assert_eq!(entity, "20261047301");
    let record = &g.state("gov-arden-sos")["records"][&entity];
    assert_eq!(record["name"], "Quarry Lane Goods LLC");
    assert_eq!(record["fields"]["management"], "Member-managed");
    g.page("ada", &format!("http://{sos}/cases/{case}/confirmation"));
    g.page("ada", &format!("http://{sos}/records/{entity}"));
    let html = g.page("bob", &format!("http://{sos}/search?q=quarry+lane"));
    assert!(html.contains(&format!("result-{entity}")));
    g.page("bob", &format!("http://{sos}/register/{entity}"));
    let html = g.page(
        "bob",
        &format!("http://{sos}/name-check?name=The+Quarry+Lane+Goods%2C+L.L.C."),
    );
    assert!(html.contains("Not available."), "{html}");
    // The annual report is owed by the end of the anniversary month.
    let obligations = g.state("gov-arden-sos")["obligations"]
        .as_object()
        .unwrap()
        .clone();
    assert_eq!(obligations.len(), 1);
    let ob = obligations.values().next().unwrap();
    assert_eq!(ob["label"], "2027 annual report");
    assert_eq!(cal::date(ob["due"].as_u64().unwrap()).iso(), "2027-09-30");

    // The EIN: the wrong SSN is refused as federal records would, the right one is issued.
    let frs = "frs.gov.example";
    g.open_account(
        "ada",
        frs,
        "Ada Okafor",
        "1988-04-12",
        "512-44-1234",
        "14 Quarry Lane, Port Linden, AN 97302",
        "97302",
    );
    let ein_pages = |ssn: &'static str| -> Vec<Vec<(&'static str, &'static str)>> {
        vec![
            vec![
                ("entity_type", "Limited liability company"),
                ("members", "1"),
                ("formed_in", "an"),
            ],
            vec![
                ("responsible_name", "Ada Okafor"),
                ("responsible_ssn", ssn),
                ("responsible_title", "Member"),
            ],
            vec![
                ("legal_name", "Quarry Lane Goods LLC"),
                ("trade_name", ""),
                ("mailing_address", "14 Quarry Lane, Port Linden, AN 97302"),
                ("start_date", "09/17/2026"),
                ("reason", "Started a new business"),
                ("activity", "Retail"),
                ("employees", "0"),
            ],
        ]
    };
    let pages = ein_pages("512-44-1235");
    let refs: Vec<&[(&str, &str)]> = pages.iter().map(Vec::as_slice).collect();
    let bad = g.apply("ada", frs, "ein", &refs);
    assert_eq!(
        g.post(
            "ada",
            &format!("http://{frs}/cases/{bad}/review"),
            &[("signature", "ada okafor")]
        ),
        format!("/cases/{bad}/confirmation")
    );
    let c = g.case("gov-frs", &bad);
    assert_eq!(c["status"], "rejected");
    assert!(c["reasons"][0].as_str().unwrap().contains("reference 101"));
    let pages = ein_pages("512-44-1234");
    let refs: Vec<&[(&str, &str)]> = pages.iter().map(Vec::as_slice).collect();
    let good = g.apply("ada", frs, "ein", &refs);
    g.post(
        "ada",
        &format!("http://{frs}/cases/{good}/review"),
        &[("signature", "Ada Okafor")],
    );
    let ein = g.case("gov-frs", &good)["issued"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_eq!(ein, "92-4800001");
    let html = g.page("ada", &format!("http://{frs}/cases/{good}/confirmation"));
    assert!(html.contains(&ein));

    // The sales tax license: the department checks the entity and the EIN with the other
    // offices first. A mistyped entity number is sent back for correction.
    let dor = "revenue.arden.gov.example";
    g.open_account(
        "ada",
        dor,
        "Ada Okafor",
        "04/12/1988",
        "512441234",
        "14 Quarry Lane, Port Linden, AN 97302",
        "97302",
    );
    let lic = g.apply(
        "ada",
        dor,
        "sales-tax-license",
        &[
            &[
                ("business_name", "Quarry Lane Goods LLC"),
                ("entity_number", "20261047399"),
                ("ein", &ein),
            ],
            &[
                ("location_address", "14 Quarry Lane, Port Linden, AN 97302"),
                ("start_date", "10/01/2026"),
                ("products", "Garden tools"),
            ],
            &[
                ("owner_name", "Ada Okafor"),
                ("owner_title", "Member"),
                ("owner_phone", ""),
            ],
        ],
    );
    g.post(
        "ada",
        &format!("http://{dor}/cases/{lic}/review"),
        &[("signature", "Ada Okafor")],
    );
    g.post("ada", &format!("http://{dor}/cases/{lic}/pay"), &CARD);
    let c = g.case("gov-arden-revenue", &lic);
    assert_eq!(c["status"], "corrections_required", "{c}");
    assert_eq!(c["checks"], json!({"0": "failed", "1": "matched"}));
    g.post(
        "ada",
        &format!("http://{dor}/cases/{lic}/page/1"),
        &[
            ("business_name", "Quarry Lane Goods LLC"),
            ("entity_number", &entity),
            ("ein", &ein),
        ],
    );
    g.post("ada", &format!("http://{dor}/cases/{lic}/resubmit"), &[]);
    let c = g.case("gov-arden-revenue", &lic);
    assert_eq!(c["status"], "approved", "{c}");
    let license = c["issued"].as_str().unwrap().to_owned();
    assert_eq!(license, "ST-30012001");
    assert_eq!(
        g.state("gov-arden-revenue")["payments"]
            .as_object()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        g.state("gov-arden-revenue")["payments"]["PMT-000001"]["convenience_cents"],
        38
    );
    // Ada authorises Ben, her bookkeeper.
    g.post(
        "ada",
        &format!("http://{dor}/records/{license}/team"),
        &[("member", "ben")],
    );
    (entity, ein, license)
}

#[test]
fn a_founder_forms_an_llc_gets_an_ein_and_a_sales_tax_license_and_her_bookkeeper_files() {
    let mut g = Gov::new();
    let (_, _, license) = founder(&mut g);
    let dor = "revenue.arden.gov.example";
    g.open_account(
        "ben",
        dor,
        "Ben Salas",
        "11/03/1979",
        "431229876",
        "88 Mill Street, Port Linden, AN 97301",
        "97301",
    );
    // Ben files September's return from the license's "File now" link, paying by ACH.
    let html = g.page("ben", &format!("http://{dor}/records/{license}"));
    assert!(html.contains("File now"), "{html}");
    let first = g.post(
        "ben",
        &format!("http://{dor}/services/sales-tax-return/start"),
        &[("record", &license)],
    );
    let ret = first.split('/').nth(2).unwrap().to_owned();
    assert_eq!(
        g.case("gov-arden-revenue", &ret)["answers"]["license"],
        license.as_str()
    );
    let html = g.refused(
        "ben",
        &format!("http://{dor}/cases/{ret}/page/1"),
        &[
            ("license", &license),
            ("gross_sales", "12,480.00"),
            ("exempt_sales", "abc"),
        ],
    );
    assert!(html.contains("not a dollar amount"), "{html}");
    g.post(
        "ben",
        &format!("http://{dor}/cases/{ret}/page/1"),
        &[
            ("license", &license),
            ("gross_sales", "12,480.00"),
            ("exempt_sales", "1,480"),
        ],
    );
    let html = g.page("ben", &format!("http://{dor}/cases/{ret}/review"));
    assert!(html.contains("$687.50"), "6.25% of $11,000.00: {html}");
    assert!(html.contains("September 2026"));
    g.post(
        "ben",
        &format!("http://{dor}/cases/{ret}/review"),
        &[("signature", "Ben Salas")],
    );
    let html = g.refused(
        "ben",
        &format!("http://{dor}/cases/{ret}/pay"),
        &[
            ("method", "bank"),
            ("name", "Ben Salas"),
            ("routing", "123456789"),
            ("account", "000123456"),
        ],
    );
    assert!(html.contains("routing number"));
    g.post(
        "ben",
        &format!("http://{dor}/cases/{ret}/pay"),
        &[
            ("method", "bank"),
            ("name", "Ben Salas"),
            ("routing", "123456780"),
            ("account", "000123456"),
        ],
    );
    let c = g.case("gov-arden-revenue", &ret);
    assert_eq!(c["status"], "approved", "{c}");
    assert_eq!(c["paid_cents"], 68750);
    assert_eq!(c["period"], "September 2026");
    let s = g.state("gov-arden-revenue");
    let filed: Vec<&Value> = s["obligations"].as_object().unwrap().values().collect();
    assert_eq!(filed.len(), 2, "September filed, October opened");
    assert_eq!(filed[0]["status"], "filed");
    assert_eq!(filed[1]["label"], "October 2026");
    assert_eq!(
        cal::date(filed[1]["due"].as_u64().unwrap()).iso(),
        "2026-11-20"
    );

    // Nobody files October. On November 21 the license is delinquent and a non-filing
    // notice is mailed; Ben files it on December 3 with the minimum penalty.
    g.advance(cal::Date::new(2026, 11, 21).unwrap().at(9) - g.tick);
    let s = g.state("gov-arden-revenue");
    assert_eq!(s["records"][&license]["status"], "delinquent");
    let notice = s["letters"]
        .as_object()
        .unwrap()
        .values()
        .find(|l| l["kind"] == "notice")
        .unwrap()
        .clone();
    assert!(
        notice["subject"].as_str().unwrap().contains("October 2026"),
        "{notice}"
    );
    g.advance(cal::Date::new(2026, 12, 3).unwrap().at(10) - g.tick);
    let late = g.post(
        "ben",
        &format!("http://{dor}/services/sales-tax-return/start"),
        &[("record", &license)],
    );
    let late = late.split('/').nth(2).unwrap().to_owned();
    g.post(
        "ben",
        &format!("http://{dor}/cases/{late}/page/1"),
        &[
            ("license", &license),
            ("gross_sales", "2000"),
            ("exempt_sales", "0"),
        ],
    );
    assert_eq!(g.case("gov-arden-revenue", &late)["period"], "October 2026");
    g.post(
        "ben",
        &format!("http://{dor}/cases/{late}/review"),
        &[("signature", "Ben Salas")],
    );
    let c = g.case("gov-arden-revenue", &late);
    // $125.00 tax, 1 month late: 5% is $6.25, below the $15.00 minimum.
    assert_eq!(
        (c["fee_cents"].as_u64(), c["late_cents"].as_u64()),
        (Some(12500), Some(1500))
    );
    g.post(
        "ben",
        &format!("http://{dor}/cases/{late}/pay"),
        &[
            ("method", "bank"),
            ("name", "Ben Salas"),
            ("routing", "123456780"),
            ("account", "000123456"),
        ],
    );
    let s = g.state("gov-arden-revenue");
    assert_eq!(s["cases"][&late]["status"], "approved");
    assert_eq!(
        s["records"][&license]["status"], "active",
        "filing restores good standing"
    );

    // The mailbox: notices arrive after the post's business days, and only to their addressee.
    let html = g.page("ada", "http://mailbox.post.gov.example/");
    assert!(
        html.contains("Arden Department of Revenue: Notice of non-filing"),
        "{html}"
    );
    let post = g.state("gov-post").clone();
    let piece = post["letters"]
        .as_object()
        .unwrap()
        .values()
        .find(|p| p["subject"].as_str().unwrap().contains("non-filing"))
        .unwrap();
    let id = piece["id"].as_str().unwrap();
    g.page(
        "ada",
        &format!("http://mailbox.post.gov.example/letters/{id}"),
    );
    assert_eq!(
        g.get(
            "ben",
            &format!("http://mailbox.post.gov.example/letters/{id}")
        )
        .status,
        404
    );
}

#[test]
fn unfiled_annual_reports_make_an_entity_delinquent_then_dissolved() {
    let mut g = Gov::new();
    let (entity, _, _) = founder(&mut g);
    let sos = "sos.arden.gov.example";
    // Past September 30, 2027 the entity is delinquent; 60 days on it is dissolved.
    g.advance(cal::Date::new(2027, 10, 1).unwrap().at(9) - g.tick);
    assert_eq!(
        g.state("gov-arden-sos")["records"][&entity]["status"],
        "delinquent"
    );
    let html = g.page("bob", &format!("http://{sos}/register/{entity}"));
    assert!(html.contains("Delinquent"));
    g.advance(cal::Date::new(2027, 11, 30).unwrap().at(9) - g.tick);
    assert_eq!(
        g.state("gov-arden-sos")["records"][&entity]["status"],
        "administratively dissolved"
    );
    let letters: Vec<String> = g.state("gov-arden-sos")["letters"]
        .as_object()
        .unwrap()
        .values()
        .map(|l| l["subject"].as_str().unwrap().to_owned())
        .collect();
    assert!(
        letters
            .iter()
            .any(|s| s.starts_with("Annual report past due")),
        "{letters:?}"
    );
    assert!(
        letters
            .iter()
            .any(|s| s.starts_with("Notice of administrative dissolution")),
        "{letters:?}"
    );
}

#[test]
fn an_annual_report_filed_late_pays_the_late_fee_and_restores_good_standing() {
    let mut g = Gov::new();
    let (entity, _, _) = founder(&mut g);
    let sos = "sos.arden.gov.example";
    g.advance(cal::Date::new(2027, 10, 15).unwrap().at(9) - g.tick);
    let start = g.post(
        "ada",
        &format!("http://{sos}/services/annual-report/start"),
        &[("record", &entity)],
    );
    let case = start.split('/').nth(2).unwrap().to_owned();
    g.post(
        "ada",
        &format!("http://{sos}/cases/{case}/page/1"),
        &[("entity", &entity)],
    );
    // The second page starts with what the register holds.
    let html = g.page("ada", &format!("http://{sos}/cases/{case}/page/2"));
    assert!(
        html.contains("14 Quarry Lane, Port Linden, AN 97302"),
        "{html}"
    );
    g.post(
        "ada",
        &format!("http://{sos}/cases/{case}/page/2"),
        &[
            (
                "principal_address",
                "20 Foundry Road, Port Linden, AN 97303",
            ),
            ("agent_name", "Ada Okafor"),
            ("agent_address", "14 Quarry Lane, Port Linden, AN 97302"),
            ("agent_consent", "Yes"),
            ("principals", "Ada Okafor"),
        ],
    );
    g.post(
        "ada",
        &format!("http://{sos}/cases/{case}/review"),
        &[("signature", "Ada Okafor")],
    );
    let c = g.case("gov-arden-sos", &case);
    assert_eq!(
        (c["fee_cents"].as_u64(), c["late_cents"].as_u64()),
        (Some(1000), Some(5000))
    );
    g.post("ada", &format!("http://{sos}/cases/{case}/pay"), &CARD);
    let s = g.state("gov-arden-sos");
    assert_eq!(s["records"][&entity]["status"], "active");
    assert_eq!(
        s["records"][&entity]["fields"]["principal_address"],
        "20 Foundry Road, Port Linden, AN 97303"
    );
}

const SIGN_PAGES: [&[(&str, &str)]; 2] = [
    &[
        ("site_address", "14 Quarry Lane, Port Linden, AN 97302"),
        ("zone", "c-1"),
        ("business_name", "Quarry Lane Goods LLC"),
    ],
    &[
        ("sign_type", "wall"),
        ("illuminated", "no"),
        ("contractor", "Brightline Signs"),
        ("contractor_license", "PL-SC-2231"),
        ("valuation", "4,200"),
    ],
];

#[test]
fn a_sign_permit_goes_through_plan_check_corrections_issue_and_final_inspection() {
    let mut g = Gov::new();
    let city = "permits.portlinden.gov.example";
    g.open_account(
        "ben",
        city,
        "Ben Salas",
        "11/03/1979",
        "431-22-9876",
        "88 Mill Street, Port Linden, AN 97301",
        "97301",
    );
    let case = g.apply("ben", city, "sign-permit", &SIGN_PAGES);
    assert_eq!(
        g.post(
            "ben",
            &format!("http://{city}/cases/{case}/page/2"),
            SIGN_PAGES[1]
        ),
        format!("/cases/{case}/attachments")
    );
    g.page("ben", &format!("http://{city}/cases/{case}/attachments"));
    let html = g.refused(
        "ben",
        &format!("http://{city}/cases/{case}/attachments"),
        &[(
            "plan",
            "Site address: 14 Quarry Lane, Port Linden, AN 97302\nSign area (sq ft): 48",
        )],
    );
    assert!(html.contains("incomplete"), "{html}");
    let plan = "Site address: 14 Quarry Lane, Port Linden, AN 97302\nSign area (sq ft): 48\nHeight above grade (ft): 14\nMounting: Wall, through-bolted";
    g.post(
        "ben",
        &format!("http://{city}/cases/{case}/attachments"),
        &[("plan", plan)],
    );
    g.page("ben", &format!("http://{city}/cases/{case}/review"));
    g.post(
        "ben",
        &format!("http://{city}/cases/{case}/review"),
        &[("signature", "Ben Salas")],
    );
    // $75 plus 1.5% of $4,200.
    assert_eq!(g.case("gov-portlinden", &case)["fee_cents"], 13800);
    g.post(
        "ben",
        &format!("http://{city}/cases/{case}/pay"),
        &[
            ("method", "card"),
            ("name", "Ben Salas"),
            ("card", "4242424242424242"),
            ("expiry", "01/28"),
            ("cvc", "999"),
        ],
    );
    let c = g.case("gov-portlinden", &case);
    assert_eq!(c["status"], "corrections_required", "{c}");
    assert_eq!(c["reasons"].as_array().unwrap().len(), 1);
    assert!(
        c["reasons"][0]
            .as_str()
            .unwrap()
            .contains("48 sq ft; zone C-1 allows at most 32 sq ft"),
        "{c}"
    );
    let html = g.page("ben", &format!("http://{city}/cases/{case}"));
    assert!(html.contains("comment-1") && html.contains("edit-attachments"));
    // Resubmitting the same sheet changes nothing; the revised sheet is approved.
    let revised = plan.replace("Sign area (sq ft): 48", "Sign area (sq ft): 30");
    g.post(
        "ben",
        &format!("http://{city}/cases/{case}/attachments"),
        &[("plan", &revised)],
    );
    g.post("ben", &format!("http://{city}/cases/{case}/resubmit"), &[]);
    let c = g.case("gov-portlinden", &case);
    assert_eq!(c["status"], "approved", "{c}");
    assert_eq!(c["revision"], 1);
    let permit = c["issued"].as_str().unwrap().to_owned();
    assert_eq!(permit, "SGN-2026-00312");
    let html = g.page("ben", &format!("http://{city}/records/{permit}"));
    // The epoch is a Thursday: the open dates start the next business day, Friday the 18th.
    assert!(
        html.contains("Open dates: 09/18/2026, 09/21/2026"),
        "{html}"
    );
    assert!(g
        .refused(
            "ben",
            &format!("http://{city}/records/{permit}/inspections"),
            &[("kind", "Final sign inspection"), ("date", "09/19/2026")]
        )
        .contains("not an open inspection date"));
    g.post(
        "ben",
        &format!("http://{city}/records/{permit}/inspections"),
        &[("kind", "Final sign inspection"), ("date", "09/21/2026")],
    );
    assert_eq!(
        g.state("gov-portlinden")["inspections"]["INSP-000001"]["status"],
        "scheduled"
    );
    g.advance(4 * DAY + 2 * HOUR);
    let s = g.state("gov-portlinden");
    assert_eq!(s["inspections"]["INSP-000001"]["status"], "passed");
    assert_eq!(s["records"][&permit]["status"], "finaled");
    // A permit never finaled expires after 180 days instead.
    let roof = plan.replace("Mounting: Wall, through-bolted", "Mounting: Roof frame");
    let other = g.apply("ben", city, "sign-permit", &SIGN_PAGES);
    g.post(
        "ben",
        &format!("http://{city}/cases/{other}/attachments"),
        &[("plan", &roof.replace("48", "20"))],
    );
    g.post(
        "ben",
        &format!("http://{city}/cases/{other}/review"),
        &[("signature", "Ben Salas")],
    );
    g.post(
        "ben",
        &format!("http://{city}/cases/{other}/pay"),
        &[
            ("method", "card"),
            ("name", "Ben Salas"),
            ("card", "4242424242424242"),
            ("expiry", "01/28"),
            ("cvc", "999"),
        ],
    );
    let c = g.case("gov-portlinden", &other);
    assert_eq!(
        c["status"], "rejected",
        "a roof sign is refused outright: {c}"
    );
}

#[test]
fn a_queued_building_permit_is_decided_after_ten_business_days_or_earlier_by_staff() {
    let mut g = Gov::new();
    let city = "permits.portlinden.gov.example";
    g.open_account(
        "ben",
        city,
        "Ben Salas",
        "11/03/1979",
        "431-22-9876",
        "88 Mill Street, Port Linden, AN 97301",
        "97301",
    );
    let pages: [&[(&str, &str)]; 2] = [
        &[
            ("site_address", "88 Mill Street, Port Linden, AN 97301"),
            ("zone", "MU"),
            ("work_type", "Tenant improvement"),
            ("description", "New counter and storage"),
            ("business_name", "Mill Street Bakery"),
        ],
        &[
            ("valuation", "60000"),
            ("contractor", "Harbor Build Co"),
            ("contractor_license", "PL-GC-0410"),
        ],
    ];
    let case = g.apply("ben", city, "building-permit", &pages);
    g.post("ben", &format!("http://{city}/cases/{case}/attachments"), &[("plans", "Site address: 88 Mill Street, Port Linden, AN 97301\nOccupancy: B\nFloor area (sq ft): 1800\nStories: 1")]);
    g.post(
        "ben",
        &format!("http://{city}/cases/{case}/review"),
        &[("signature", "Ben Salas")],
    );
    g.post(
        "ben",
        &format!("http://{city}/cases/{case}/pay"),
        &[
            ("method", "bank"),
            ("name", "Ben Salas"),
            ("routing", "123456780"),
            ("account", "55512345"),
        ],
    );
    let c = g.case("gov-portlinden", &case);
    assert_eq!(c["status"], "in_review");
    assert_eq!(cal::date(c["due"].as_u64().unwrap()).iso(), "2026-10-01");
    let html = g.page("anyone", &format!("http://{city}/status?case={case}"));
    assert!(html.contains("October 1, 2026"), "{html}");
    g.advance(9 * DAY);
    assert_eq!(g.case("gov-portlinden", &case)["status"], "in_review");
    g.advance(6 * DAY);
    let c = g.case("gov-portlinden", &case);
    assert_eq!(c["status"], "approved", "{c}");

    // With staff at the counter, a reviewer can send it back before the queue would.
    let mut g = Gov::new();
    g.states.get_mut("gov-portlinden").unwrap()["staff"] = json!(["reviewer"]);
    g.open_account(
        "ben",
        city,
        "Ben Salas",
        "11/03/1979",
        "431-22-9876",
        "88 Mill Street, Port Linden, AN 97301",
        "97301",
    );
    let case = g.apply("ben", city, "building-permit", &pages);
    g.post("ben", &format!("http://{city}/cases/{case}/attachments"), &[("plans", "Site address: 88 Mill Street, Port Linden, AN 97301\nOccupancy: B\nFloor area (sq ft): 1800\nStories: 1")]);
    g.post(
        "ben",
        &format!("http://{city}/cases/{case}/review"),
        &[("signature", "Ben Salas")],
    );
    g.post(
        "ben",
        &format!("http://{city}/cases/{case}/pay"),
        &[
            ("method", "bank"),
            ("name", "Ben Salas"),
            ("routing", "123456780"),
            ("account", "55512345"),
        ],
    );
    let html = g.page("reviewer", &format!("http://{city}/staff"));
    assert!(html.contains(&format!("staff-case-{case}")));
    g.page("reviewer", &format!("http://{city}/staff/cases/{case}"));
    assert_eq!(g.get("ben", &format!("http://{city}/staff")).status, 400);
    g.post(
        "reviewer",
        &format!("http://{city}/staff/cases/{case}"),
        &[
            ("decision", "corrections"),
            (
                "comment",
                "Show the accessible route to the restroom on sheet A2.",
            ),
        ],
    );
    let c = g.case("gov-portlinden", &case);
    assert_eq!(c["status"], "corrections_required");
    assert_eq!(c["comments"][0]["by"], "reviewer");
    // Ignored for 180 days, the case closes.
    g.advance(181 * DAY);
    assert_eq!(g.case("gov-portlinden", &case)["status"], "withdrawn");
}

#[test]
fn a_person_the_records_do_not_know_is_mailed_a_code_and_locked_out_after_three_misses() {
    let mut g = Gov::new();
    let sos = "sos.arden.gov.example";
    g.open_account(
        "cy",
        sos,
        "Cy Newcomer",
        "02/02/1990",
        "523-11-0000",
        "5 Pier Road, Port Linden, AN 97301",
        "97301",
    );
    let a = g.state("gov-arden-sos")["accounts"]["cy"].clone();
    assert_eq!(a["verified"], false);
    let code = a["code"].as_str().unwrap().to_owned();
    // Unverified, filing is refused; the code is in the post, arriving in three business days.
    assert!(g
        .refused("cy", &format!("http://{sos}/services/llc/start"), &[])
        .contains("verify your identity"));
    let html = g.page("cy", "http://mailbox.post.gov.example/");
    assert!(html.contains("Expected September 22, 2026"), "{html}");
    assert!(!html.contains(&code));
    g.advance(5 * DAY + 6 * HOUR);
    let html = g.page("cy", "http://mailbox.post.gov.example/");
    assert!(html.contains("Your identity verification code"), "{html}");
    g.post(
        "cy",
        &format!("http://{sos}/account/verify"),
        &[("code", &code)],
    );
    assert_eq!(g.state("gov-arden-sos")["accounts"]["cy"]["verified"], true);

    g.open_account(
        "dee",
        sos,
        "Dee Stranger",
        "03/03/1991",
        "523-11-0001",
        "6 Pier Road, Port Linden, AN 97301",
        "97301",
    );
    for left in ["2 attempts left", "1 attempt left", "now locked"] {
        assert!(g
            .refused(
                "dee",
                &format!("http://{sos}/account/verify"),
                &[("code", "000000")]
            )
            .contains(left));
    }
    let right = g.state("gov-arden-sos")["accounts"]["dee"]["code"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(g
        .refused(
            "dee",
            &format!("http://{sos}/account/verify"),
            &[("code", &right)]
        )
        .contains("locked"));
}

#[test]
fn only_named_offices_may_post_letters_and_every_empty_office_serves_its_pages() {
    let mut g = Gov::new();
    let r = g.send(
        "mallory",
        HttpRequest::json(
            "POST",
            "http://post.gov.example/api/deliver",
            &json!({"to": "ada", "subject": "Final notice"}),
        )
        .unwrap(),
    );
    assert_eq!(r.status, 403);
    for (id, _) in SEEDS {
        let host = g.hosts.iter().find(|(_, v)| **v == id).unwrap().0.clone();
        let html = g.page("visitor", &format!("http://{host}/"));
        assert!(html.contains("An official website of"), "{id}");
    }
    for path in [
        "/account",
        "/status",
        "/status?case=SOS-2026-999999",
        "/search",
        "/name-check",
        "/services/llc",
    ] {
        g.page("visitor", &format!("http://sos.arden.gov.example{path}"));
    }
    g.open_account(
        "ada",
        "sos.arden.gov.example",
        "Ada Okafor",
        "04/12/1988",
        "512441234",
        "14 Quarry Lane, Port Linden, AN 97302",
        "97302",
    );
    g.page("ada", "http://sos.arden.gov.example/account");
}

#[test]
fn seeds_with_authoring_slips_are_refused_at_load() {
    let ctx = ctx("", "", 0, "x");
    for bad in [
        json!({"programs": {"x": {"pages": [{"fields": [{"name": "a", "kind": "colour"}]}]}}}),
        json!({"programs": {"x": {"pages": [{"fields": [{"name": "a", "kind": "choice"}]}]}}}),
        json!({"programs": {"x": {"review": {"mode": "someday"}}}}),
        json!({"programs": {"x": {"issue": {"kind": "k", "obligations": [{"program": "nope", "every": "month"}]}}}}),
        json!({"programs": {"bad id": {}}}),
    ] {
        assert!(
            AgencyService.initialize(bad.clone(), &ctx).is_err(),
            "{bad}"
        );
    }
}

/// A world can seed what an office already holds — a record and the filing it owes —
/// with no timer behind it; the first request after the due date marks it overdue.
#[test]
fn a_seeded_obligation_falls_overdue_the_first_time_the_office_is_touched() {
    let mut g = Gov::new();
    let seed = json!({
        "records": {"20250000042": {"number": "20250000042", "kind": "llc", "label": "Limited liability company", "program": "llc",
                                    "name": "Harbor Kites LLC", "status": "active", "owner": "ada", "issued": 0, "since": "2025-09-12"}},
        "obligations": {"seed-1": {"id": "seed-1", "record": "20250000042", "program": "annual-report", "spec": 0, "seq": 1,
                                   "label": "2026 annual report", "due": cal::Date::new(2026, 9, 30).unwrap().end(), "status": "open"}},
    });
    let def: Value = serde_json::from_str(SEEDS[2].1).unwrap();
    let mut initial = def["initial_state"].clone();
    for k in ["records", "obligations"] {
        initial[k] = seed[k].clone();
    }
    initial["residents"] = serde_json::from_str(RESIDENTS).unwrap();
    let state = AgencyService
        .initialize(initial, &ctx("", "", 0, "gov-arden-sos"))
        .unwrap();
    g.states.insert("gov-arden-sos".into(), state);
    g.page("anyone", "http://sos.arden.gov.example/");
    assert_eq!(
        g.state("gov-arden-sos")["records"]["20250000042"]["status"],
        "active"
    );
    g.tick = cal::Date::new(2026, 10, 2).unwrap().at(9);
    g.page(
        "anyone",
        "http://sos.arden.gov.example/register/20250000042",
    );
    let s = g.state("gov-arden-sos");
    assert_eq!(s["records"]["20250000042"]["status"], "delinquent");
    assert_eq!(s["obligations"]["seed-1"]["status"], "overdue");
    assert_eq!(s["letters"]["L-000001"]["to"], "ada");
    // The next year's report is owed, with a timer like any other.
    assert_eq!(s["obligations"]["OB-000001"]["label"], "2027 annual report");
    assert!(g.timers.iter().any(|t| t.token == "lapse:seed-1"));
}
