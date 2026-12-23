//! Captures fixtures from a real Google account.
//!
//! Recurring series and Google's expansion of them (for `takt-recur`):
//!     cargo run -p takt-google --example capture -- \
//!         --config <config.toml> --email you@gmail.com --calendar takt-fixtures \
//!         --from 2026-01-01 --to 2028-01-01 --out crates/takt-recur/tests/fixtures
//!
//! The series the web recording edits (see the recurrence spec, section 1):
//!     cargo run -p takt-google --example capture -- \
//!         --config <config.toml> --email you@gmail.com --calendar takt-web --seed 2027-01-05
//!
//! Every event of a calendar, cancelled ones included:
//!     cargo run -p takt-google --example capture -- \
//!         --config <config.toml> --email you@gmail.com --calendar takt-web \
//!         --snapshot before --out crates/takt/tests/fixtures/web
//!
//! The same edits made through the API the way takt would make them, on a
//! calendar seeded with `--seed` (`--probe` takes no value; put it last):
//!     cargo run -p takt-google --example capture -- \
//!         --config <config.toml> --email you@gmail.com --calendar takt-api --probe

use std::collections::HashMap;
use std::path::PathBuf;

use chrono::{DateTime, NaiveDate, TimeDelta, TimeZone, Utc};
use serde::Deserialize;
use serde_json::{Value, json};
use takt_google::model::{EventFields, Item};
use takt_google::{
    Auth, Endpoints, GoogleClient, KeyringTokenStore, OAuthClient, SendUpdates, TokenStore,
    new_event_id,
};

#[derive(Deserialize)]
struct Config {
    google: GoogleSection,
}

#[derive(Deserialize)]
struct GoogleSection {
    client_id: String,
    client_secret: String,
}

fn arg(args: &HashMap<String, String>, name: &str) -> String {
    args.get(name)
        .cloned()
        .unwrap_or_else(|| panic!("missing --{name}"))
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let raw: Vec<String> = std::env::args().skip(1).collect();
    let args: HashMap<String, String> = raw
        .chunks(2)
        .map(|pair| {
            (
                pair[0].trim_start_matches("--").to_owned(),
                pair.get(1).cloned().unwrap_or_default(),
            )
        })
        .collect();
    let config: Config = toml::from_str(&std::fs::read_to_string(arg(&args, "config"))?)?;
    let email = arg(&args, "email");
    let calendar_name = arg(&args, "calendar");

    let refresh = KeyringTokenStore
        .get(&email)?
        .ok_or("no refresh token for that email; sign in with takt first")?;
    let endpoints = Endpoints::google();
    let http = reqwest::Client::new();
    let oauth = OAuthClient {
        client_id: config.google.client_id,
        client_secret: config.google.client_secret,
    };
    let client = GoogleClient::new(
        http.clone(),
        endpoints.clone(),
        Auth::new(http, endpoints.token, oauth, refresh),
    );

    let mut calendar_id = None;
    let mut calendar_tz = None;
    let mut page_token: Option<String> = None;
    loop {
        let page = client
            .calendar_list_page(None, page_token.as_deref())
            .await?;
        if let Some(c) = page
            .items
            .iter()
            .find(|c| c.fields.display_name() == calendar_name)
        {
            calendar_id = Some(c.fields.id.clone());
            calendar_tz = c.fields.time_zone.clone();
        }
        match page.next_page_token {
            Some(next) => page_token = Some(next),
            None => break,
        }
    }
    let calendar_id = calendar_id.ok_or("calendar not found")?;

    if let Some(first) = args.get("seed") {
        let first = NaiveDate::parse_from_str(first, "%Y-%m-%d")?;
        let zone = calendar_tz.clone().ok_or("the calendar has no time zone")?;
        return seed(&client, &calendar_id, &zone, first).await;
    }
    if args.contains_key("probe") {
        return probe(&client, &calendar_id).await;
    }
    if let Some(name) = args.get("snapshot") {
        let out = PathBuf::from(arg(&args, "out"));
        std::fs::create_dir_all(&out)?;
        return snapshot(&client, &calendar_id, name, &out).await;
    }

    let day = |name: &str| -> Result<_, Box<dyn std::error::Error>> {
        let d = NaiveDate::parse_from_str(&arg(&args, name), "%Y-%m-%d")?;
        Ok(Utc.from_utc_datetime(&d.and_hms_opt(0, 0, 0).unwrap()))
    };
    let (from, to) = (day("from")?, day("to")?);
    let out = PathBuf::from(arg(&args, "out"));
    std::fs::create_dir_all(&out)?;

    let mut events: Vec<Item<EventFields>> = Vec::new();
    let mut page_token: Option<String> = None;
    loop {
        let page = client
            .events_page(&calendar_id, None, page_token.as_deref())
            .await?;
        events.extend(page.items);
        match page.next_page_token {
            Some(next) => page_token = Some(next),
            None => break,
        }
    }

    let mut scrubber = Scrubber::default();
    for master in events
        .iter()
        .filter(|e| !e.fields.recurrence.is_empty() && !e.fields.is_cancelled())
    {
        let exceptions: Vec<Value> = events
            .iter()
            .filter(|e| e.fields.recurring_event_id.as_deref() == Some(master.fields.id.as_str()))
            .map(|e| e.raw.clone())
            .collect();
        let instances: Vec<Value> = client
            .instances(&calendar_id, &master.fields.id, from, to)
            .await?
            .into_iter()
            .map(|i| i.raw)
            .collect();
        let name = master
            .fields
            .summary
            .clone()
            .unwrap_or_else(|| master.fields.id.clone());
        let mut fixture = json!({
            "name": name,
            "range": {"start": from.to_rfc3339(), "end": to.to_rfc3339()},
            "calendarTimeZone": calendar_tz,
            "master": master.raw,
            "exceptions": exceptions,
            "instances": instances,
        });
        scrubber.scrub(&mut fixture);
        let slug: String = name
            .to_lowercase()
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
            .collect();
        let id_part = master
            .fields
            .id
            .replace(|c: char| !c.is_ascii_alphanumeric(), "_");
        let file = out.join(format!("{}-{}.json", slug.trim_matches('-'), id_part));
        std::fs::write(&file, serde_json::to_string_pretty(&fixture)?)?;
        println!("wrote {}", file.display());
    }
    Ok(())
}

/// One series the recording edits: its title says which edit to make.
struct Seed {
    title: &'static str,
    all_day: bool,
    /// `None` never ends.
    count: Option<u32>,
}

const SEEDS: &[Seed] = &[
    Seed {
        title: "S01 rename, all events",
        all_day: false,
        count: Some(10),
    },
    Seed {
        title: "S02 move 3rd an hour later, all events",
        all_day: false,
        count: Some(10),
    },
    Seed {
        title: "S03 move 3rd to Wednesday, all events",
        all_day: false,
        count: Some(10),
    },
    Seed {
        title: "S04 rename 4th, this and following",
        all_day: false,
        count: Some(10),
    },
    Seed {
        title: "S05 move 4th an hour later, this and following",
        all_day: false,
        count: Some(10),
    },
    Seed {
        title: "S06 rule to Tue and Thu, all events",
        all_day: false,
        count: Some(10),
    },
    Seed {
        title: "S07 rule to Tue and Thu from 4th, this and following",
        all_day: false,
        count: Some(10),
    },
    Seed {
        title: "S08 delete 4th, this and following",
        all_day: false,
        count: Some(10),
    },
    Seed {
        title: "S09 rename 4th, this and following",
        all_day: false,
        count: None,
    },
    Seed {
        title: "S10 move 4th a day later, this and following",
        all_day: true,
        count: Some(10),
    },
    Seed {
        title: "S11 4th does not repeat, all events",
        all_day: false,
        count: Some(10),
    },
];

/// The same side of an event an hour later, or a day later when all-day.
fn later(side: &Value) -> Value {
    if let Some(date) = side["date"]
        .as_str()
        .and_then(|d| d.parse::<NaiveDate>().ok())
    {
        return json!({"date": (date + TimeDelta::days(1)).to_string()});
    }
    let at = DateTime::parse_from_rfc3339(side["dateTime"].as_str().unwrap_or_default())
        .expect("an instance has a start and an end");
    let mut side = side.clone();
    side["dateTime"] = (at + TimeDelta::hours(1)).to_rfc3339().into();
    side
}

/// Inserts one weekly series per scenario, starting on `first` (a Tuesday),
/// 12:00 to 13:00 in `zone`. In each, the 6th occurrence is moved, the 7th
/// deleted and the 8th retitled.
async fn seed(
    client: &GoogleClient,
    calendar_id: &str,
    zone: &str,
    first: NaiveDate,
) -> Result<(), Box<dyn std::error::Error>> {
    for seed in SEEDS {
        let rule = match seed.count {
            Some(count) => format!("RRULE:FREQ=WEEKLY;COUNT={count};BYDAY=TU"),
            None => "RRULE:FREQ=WEEKLY;BYDAY=TU".to_owned(),
        };
        let (start, end) = if seed.all_day {
            (
                json!({"date": first.to_string()}),
                json!({"date": (first + TimeDelta::days(1)).to_string()}),
            )
        } else {
            (
                json!({"dateTime": format!("{first}T12:00:00"), "timeZone": zone}),
                json!({"dateTime": format!("{first}T13:00:00"), "timeZone": zone}),
            )
        };
        let body = json!({
            "id": new_event_id(), "summary": seed.title,
            "start": start, "end": end, "recurrence": [rule],
        });
        let series = client
            .insert_event(calendar_id, &body, SendUpdates::None)
            .await?;
        let from = Utc.from_utc_datetime(&first.and_hms_opt(0, 0, 0).unwrap()) - TimeDelta::days(1);
        let mut instances = client
            .instances(
                calendar_id,
                &series.fields.id,
                from,
                from + TimeDelta::weeks(8),
            )
            .await?;
        instances.sort_by(|a, b| a.fields.id.cmp(&b.fields.id));
        let [.., sixth, seventh, eighth] = instances.as_slice() else {
            return Err("Google returned fewer than eight occurrences".into());
        };
        let moved = json!({"start": later(&sixth.raw["start"]), "end": later(&sixth.raw["end"])});
        client
            .patch_event(
                calendar_id,
                &sixth.fields.id,
                &moved,
                None,
                SendUpdates::None,
            )
            .await?;
        client
            .delete_event(calendar_id, &seventh.fields.id, None, SendUpdates::None)
            .await?;
        let retitled = json!({"summary": format!("{} (8th, retitled)", seed.title)});
        client
            .patch_event(
                calendar_id,
                &eighth.fields.id,
                &retitled,
                None,
                SendUpdates::None,
            )
            .await?;
        println!("seeded {}", seed.title);
    }
    Ok(())
}

/// Keys that name an event rather than describe it; a split's new series
/// drops them.
const IDENTITY: &[&str] = &[
    "id",
    "etag",
    "iCalUID",
    "htmlLink",
    "created",
    "updated",
    "creator",
    "organizer",
    "sequence",
    "hangoutLink",
];

/// `side` moved by `days` and `hours`, keeping its form (date or dateTime).
fn shifted(side: &Value, days: i64, hours: i64) -> Value {
    if let Some(date) = side["date"]
        .as_str()
        .and_then(|d| d.parse::<NaiveDate>().ok())
    {
        return json!({"date": (date + TimeDelta::days(days)).to_string()});
    }
    let at = DateTime::parse_from_rfc3339(side["dateTime"].as_str().unwrap_or_default())
        .expect("a timed series has a dateTime");
    let mut side = side.clone();
    side["dateTime"] = (at + TimeDelta::days(days) + TimeDelta::hours(hours))
        .to_rfc3339()
        .into();
    side
}

/// The `UNTIL` value that ends a series on the day before the occurrence
/// `days` after its start: the last second of that day in the start's offset,
/// in UTC, or the day itself when all-day.
fn until_before(start: &Value, days: i64) -> String {
    if let Some(date) = start["date"]
        .as_str()
        .and_then(|d| d.parse::<NaiveDate>().ok())
    {
        return (date + TimeDelta::days(days - 1))
            .format("%Y%m%d")
            .to_string();
    }
    let at = DateTime::parse_from_rfc3339(start["dateTime"].as_str().unwrap_or_default())
        .expect("a timed series has a dateTime");
    let day = at.date_naive() + TimeDelta::days(days - 1);
    let last = day
        .and_hms_opt(23, 59, 59)
        .unwrap()
        .and_local_timezone(*at.offset())
        .unwrap();
    last.with_timezone(&Utc)
        .format("%Y%m%dT%H%M%SZ")
        .to_string()
}

/// Splits `master` at its 4th occurrence (21 days after its start): inserts a
/// copy from there with `changes` merged in and `rule` as its recurrence, then
/// ends the old series the day before.
async fn split(
    client: &GoogleClient,
    calendar_id: &str,
    master: &Value,
    changes: Value,
    rule: &str,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut body = master.clone();
    let map = body.as_object_mut().ok_or("a master is an object")?;
    for key in IDENTITY {
        map.remove(*key);
    }
    map.insert("id".into(), new_event_id().into());
    map.insert("start".into(), shifted(&master["start"], 21, 0));
    map.insert("end".into(), shifted(&master["end"], 21, 0));
    if let Value::Object(changes) = changes {
        map.extend(changes);
    }
    map.insert("recurrence".into(), json!([rule]));
    client
        .insert_event(calendar_id, &body, SendUpdates::None)
        .await?;
    shorten(client, calendar_id, master).await
}

/// Ends `master` on the day before its 4th occurrence.
async fn shorten(
    client: &GoogleClient,
    calendar_id: &str,
    master: &Value,
) -> Result<(), Box<dyn std::error::Error>> {
    let rule = format!(
        "RRULE:FREQ=WEEKLY;UNTIL={};BYDAY=TU",
        until_before(&master["start"], 21)
    );
    client
        .patch_event(
            calendar_id,
            master["id"].as_str().unwrap_or_default(),
            &json!({"recurrence": [rule]}),
            None,
            SendUpdates::None,
        )
        .await?;
    Ok(())
}

/// Makes the S01-S11 edits through the API on a calendar seeded with
/// [`seed`]: "all events" as one patch of the series, "this and following" as
/// an insert of the new series followed by a patch that ends the old one.
/// Nothing else is sent, so a snapshot afterwards shows what Google does by
/// itself.
async fn probe(client: &GoogleClient, calendar_id: &str) -> Result<(), Box<dyn std::error::Error>> {
    let mut masters: Vec<Value> = Vec::new();
    let mut page_token: Option<String> = None;
    loop {
        let page = client
            .events_page(calendar_id, None, page_token.as_deref())
            .await?;
        masters.extend(
            page.items
                .into_iter()
                .filter(|e| !e.fields.recurrence.is_empty() && !e.fields.is_cancelled())
                .map(|e| e.raw),
        );
        match page.next_page_token {
            Some(next) => page_token = Some(next),
            None => break,
        }
    }
    for master in &masters {
        let title = master["summary"].as_str().unwrap_or_default();
        let id = master["id"].as_str().unwrap_or_default();
        let (start, end) = (&master["start"], &master["end"]);
        let scenario = title.get(..3).unwrap_or_default();
        let patch = match scenario {
            "S01" => Some(json!({"summary": "S01 renamed"})),
            "S02" => Some(json!({"start": shifted(start, 0, 1), "end": shifted(end, 0, 1)})),
            "S03" => Some(json!({
                "start": shifted(start, 1, 0), "end": shifted(end, 1, 0),
                "recurrence": ["RRULE:FREQ=WEEKLY;COUNT=10;BYDAY=WE"],
            })),
            "S06" => Some(json!({"recurrence": ["RRULE:FREQ=WEEKLY;WKST=SU;BYDAY=TU,TH"]})),
            "S11" => Some(json!({
                "recurrence": null,
                "start": shifted(start, 21, 0), "end": shifted(end, 21, 0),
            })),
            _ => None,
        };
        if let Some(patch) = patch {
            client
                .patch_event(calendar_id, id, &patch, None, SendUpdates::None)
                .await?;
        }
        let (changes, rule) = match scenario {
            "S04" => (
                json!({"summary": "S04 renamed"}),
                "RRULE:FREQ=WEEKLY;COUNT=7;BYDAY=TU",
            ),
            "S05" => (
                json!({"start": shifted(start, 21, 1), "end": shifted(end, 21, 1)}),
                "RRULE:FREQ=WEEKLY;COUNT=7;BYDAY=TU",
            ),
            "S07" => (json!({}), "RRULE:FREQ=WEEKLY;WKST=SU;BYDAY=TU,TH"),
            "S09" => (
                json!({"summary": "S09 renamed"}),
                "RRULE:FREQ=WEEKLY;BYDAY=TU",
            ),
            "S10" => (
                json!({"start": shifted(start, 22, 0), "end": shifted(end, 22, 0)}),
                "RRULE:FREQ=WEEKLY;COUNT=10;BYDAY=WE",
            ),
            "S08" => {
                shorten(client, calendar_id, master).await?;
                println!("probed {title}");
                continue;
            }
            _ => {
                println!("probed {title}");
                continue;
            }
        };
        split(client, calendar_id, master, changes, rule).await?;
        println!("probed {title}");
    }
    Ok(())
}

/// Writes every event of the calendar, cancelled ones included, to
/// `<out>/<name>.json`, sorted by ID, with email addresses replaced.
async fn snapshot(
    client: &GoogleClient,
    calendar_id: &str,
    name: &str,
    out: &std::path::Path,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut events: Vec<Value> = Vec::new();
    let mut page_token: Option<String> = None;
    loop {
        let page = client
            .events_page(calendar_id, None, page_token.as_deref())
            .await?;
        events.extend(page.items.into_iter().map(|item| item.raw));
        match page.next_page_token {
            Some(next) => page_token = Some(next),
            None => break,
        }
    }
    events.sort_by(|a, b| a["id"].as_str().cmp(&b["id"].as_str()));
    let mut scrubber = Scrubber::default();
    for event in &mut events {
        // The link encodes the calendar's address.
        if let Some(fields) = event.as_object_mut() {
            fields.remove("htmlLink");
        }
        scrubber.emails(event);
    }
    let file = out.join(format!("{name}.json"));
    std::fs::write(
        &file,
        serde_json::to_string_pretty(&json!({"events": events}))?,
    )?;
    println!("wrote {} events to {}", events.len(), file.display());
    Ok(())
}

/// Keys that survive scrubbing on masters, exceptions and instances.
const ALLOWED: &[&str] = &[
    "id",
    "status",
    "summary",
    "start",
    "end",
    "recurrence",
    "recurringEventId",
    "originalStartTime",
    "iCalUID",
    "eventType",
    "kind",
];

/// Keeps only allowlisted keys on every event; as a safety net, replaces every
/// value under an `email` key, at any depth, with a stable placeholder.
#[derive(Default)]
struct Scrubber {
    emails: HashMap<String, String>,
}

impl Scrubber {
    fn scrub(&mut self, fixture: &mut Value) {
        let Some(map) = fixture.as_object_mut() else {
            return;
        };
        for key in ["master", "exceptions", "instances"] {
            match map.get_mut(key) {
                Some(Value::Array(events)) => events.iter_mut().for_each(|e| self.event(e)),
                Some(event) => self.event(event),
                None => {}
            }
        }
    }

    fn event(&mut self, event: &mut Value) {
        if let Value::Object(map) = event {
            map.retain(|key, _| ALLOWED.contains(&key.as_str()));
        }
        self.emails(event);
    }

    fn emails(&mut self, value: &mut Value) {
        match value {
            Value::Object(map) => {
                for (key, v) in map.iter_mut() {
                    match v {
                        Value::String(email) if key == "email" => {
                            let n = self.emails.len() + 1;
                            let placeholder = self
                                .emails
                                .entry(email.clone())
                                .or_insert_with(|| format!("person{n}@example.com"));
                            *v = Value::String(placeholder.clone());
                        }
                        _ => self.emails(v),
                    }
                }
            }
            Value::Array(items) => items.iter_mut().for_each(|v| self.emails(v)),
            _ => {}
        }
    }
}
