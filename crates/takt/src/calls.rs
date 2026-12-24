//! Finding the video call of an event. Pure: no GPUI types.
//!
//! An event keeps its call in one of four places. They are tried in this
//! order: `conferenceData.entryPoints` (the video entry), `hangoutLink`,
//! `location`, then `description`, which may be HTML. The first three are
//! structured: what is in them is a call, whichever service runs it. In free
//! text only a link that is recognisably a meeting counts, so an agenda
//! linking a Zoom support page or a Meet landing page does not become a call.
//! Only `https` links count. Web links stay web links: takt does not turn a
//! Zoom or Teams link into an app scheme, the service's own page does that.

use serde_json::Value;

/// The service that runs a call.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Service {
    Meet,
    Zoom,
    Teams,
    Webex,
    Whereby,
    Jitsi,
    Around,
    Discord,
    Slack,
    GoTo,
    /// A video entry point Google gave for a service takt does not know.
    Other,
}

impl Service {
    pub fn name(self) -> &'static str {
        match self {
            Service::Meet => "Google Meet",
            Service::Zoom => "Zoom",
            Service::Teams => "Teams",
            Service::Webex => "Webex",
            Service::Whereby => "Whereby",
            Service::Jitsi => "Jitsi",
            Service::Around => "Around",
            Service::Discord => "Discord",
            Service::Slack => "Slack huddle",
            Service::GoTo => "GoTo",
            Service::Other => "call",
        }
    }
}

/// A call to join.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Call {
    pub service: Service,
    pub url: String,
}

impl Call {
    /// "Join Zoom".
    pub fn join_label(&self) -> String {
        format!("Join {}", self.service.name())
    }
}

/// The call of an event's JSON, if it has one.
pub fn find_call(raw: &Value) -> Option<Call> {
    let video = raw["conferenceData"]["entryPoints"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|point| point["entryPointType"].as_str() == Some("video"))
        .filter_map(|point| point["uri"].as_str());
    for uri in video.chain(raw["hangoutLink"].as_str()) {
        let uri = uri.trim();
        if https_host(uri).is_some() {
            let service = classify(uri).unwrap_or(Service::Other);
            return Some(Call {
                service,
                url: uri.to_owned(),
            });
        }
    }
    ["location", "description"]
        .into_iter()
        .filter_map(|field| raw[field].as_str())
        .find_map(call_in_text)
}

/// The first call linked in `text`, which is plain or light HTML: addresses in
/// `href`s and in the text itself, `&amp;` and its kind read as what they
/// stand for.
pub fn call_in_text(text: &str) -> Option<Call> {
    candidates(text).into_iter().find_map(|url| {
        let url = unwrap_redirect(&url);
        classify(&url).map(|service| Call { service, url })
    })
}

/// A location as it is shown in a list: one that is nothing but a call's
/// address reads as the service.
pub fn place(location: &str) -> &str {
    let address = location.trim();
    if !address.starts_with("https://") || address.contains(char::is_whitespace) {
        return location;
    }
    call_in_text(address).map_or(location, |call| call.service.name())
}

/// Every `https://` address in `text`, in order. One that sits inside another
/// (a redirect's target) is part of that one.
fn candidates(text: &str) -> Vec<String> {
    const STOPS: [&str; 7] = [
        "&quot;", "&lt;", "&gt;", "&#39;", "&#34;", "&apos;", "&nbsp;",
    ];
    let lower = text.to_ascii_lowercase();
    let mut found = Vec::new();
    let mut from = 0;
    while let Some(at) = lower[from..].find("https://") {
        let start = from + at;
        let mut end = text.len();
        for (offset, c) in text[start..].char_indices() {
            if c.is_whitespace() || matches!(c, '<' | '>' | '"' | '\'' | '\\' | '`') {
                end = start + offset;
                break;
            }
        }
        for stop in STOPS {
            if let Some(at) = lower[start..end].find(stop) {
                end = end.min(start + at);
            }
        }
        let url = unescape(&text[start..end]);
        found.push(trim_end(&url).to_owned());
        from = end.max(start + 1);
    }
    found
}

/// Reads the entities that turn up in links: `&amp;` mostly.
fn unescape(text: &str) -> String {
    text.replace("&amp;", "&")
        .replace("&#38;", "&")
        .replace("&#x26;", "&")
        .replace("&#61;", "=")
        .replace("&#47;", "/")
}

/// An address at the end of a sentence or in brackets does not own the
/// punctuation after it.
fn trim_end(url: &str) -> &str {
    let mut url = url;
    loop {
        let Some(last) = url.chars().last() else {
            return url;
        };
        let strip = match last {
            '.' | ',' | ';' | ':' | '!' | '?' | ']' | '}' | '*' => true,
            // A bracket belongs to the address when it has its partner.
            ')' => url.matches('(').count() < url.matches(')').count(),
            _ => false,
        };
        if !strip {
            return url;
        }
        url = &url[..url.len() - last.len_utf8()];
    }
}

/// `https://www.google.com/url?q=<address>&...`, which Google puts around
/// the links of a description, is the address inside it.
fn unwrap_redirect(url: &str) -> String {
    let Some((host, path)) = https_host(url).zip(url_path(url)) else {
        return url.to_owned();
    };
    if !(host == "www.google.com" || host == "google.com") || !path.starts_with("/url") {
        return url.to_owned();
    }
    let query = url.split_once('?').map_or("", |(_, query)| query);
    for pair in query.split('&') {
        if let Some(("q" | "url", value)) = pair.split_once('=') {
            let target = percent_decode(value);
            if https_host(&target).is_some() {
                return target;
            }
        }
    }
    url.to_owned()
}

fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let hex = |b: u8| (b as char).to_digit(16);
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        let pair = bytes
            .get(at + 1)
            .copied()
            .and_then(hex)
            .zip(bytes.get(at + 2).copied().and_then(hex));
        match (bytes[at], pair) {
            (b'%', Some((high, low))) => {
                out.push((high * 16 + low) as u8);
                at += 3;
            }
            (b'+', _) => {
                out.push(b' ');
                at += 1;
            }
            (byte, _) => {
                out.push(byte);
                at += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The host of an `https` address, lower case; `None` for anything else, and
/// for a host with a user name, a port other than the usual one or letters no
/// host has.
fn https_host(url: &str) -> Option<String> {
    url.get(..8)
        .filter(|s| s.eq_ignore_ascii_case("https://"))?;
    let rest = &url[8..];
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let host = rest[..end].to_ascii_lowercase();
    let host = host.strip_suffix(":443").unwrap_or(&host);
    let valid = !host.is_empty()
        && host.contains('.')
        && !host.starts_with('.')
        && !host.ends_with('.')
        && host
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-');
    valid.then(|| host.to_owned())
}

/// The path of an address, from its first slash, without query or fragment.
fn url_path(url: &str) -> Option<String> {
    let rest = &url[url.find("://")? + 3..];
    let from = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let tail = &rest[from..];
    let path = tail.split(['?', '#']).next().unwrap_or_default();
    Some(path.to_owned())
}

fn on_domain(host: &str, domain: &str) -> bool {
    host == domain || host.strip_suffix(domain).is_some_and(|p| p.ends_with('.'))
}

/// A path's first segments, each non-empty.
fn segments(path: &str) -> Vec<&str> {
    path.split('/').filter(|s| !s.is_empty()).collect()
}

/// A Meet code: `abc-defg-hij`.
fn is_meet_code(segment: &str) -> bool {
    let parts: Vec<&str> = segment.split('-').collect();
    parts.len() == 3
        && [3, 4, 3]
            .iter()
            .zip(&parts)
            .all(|(len, part)| part.len() == *len && part.chars().all(|c| c.is_ascii_lowercase()))
}

/// The service a meeting address belongs to, when it is a way into a meeting
/// and not just a page of the service.
pub fn classify(url: &str) -> Option<Service> {
    let host = https_host(url)?;
    let path = url_path(url)?;
    let parts = segments(&path);
    let first = parts.first().copied().unwrap_or_default();
    let has = |n: usize| parts.len() >= n;

    if host == "meet.google.com" {
        let ok = is_meet_code(first) || (first == "lookup" && has(2));
        return ok.then_some(Service::Meet);
    }
    if host == "g.co" && first == "meet" && has(2) {
        return Some(Service::Meet);
    }
    if ["zoom.us", "zoom.com", "zoomgov.com"]
        .iter()
        .any(|d| on_domain(&host, d))
    {
        let ok = match first {
            "j" | "my" | "w" => has(2),
            "wc" => parts.get(1) == Some(&"join") && has(3),
            _ => false,
        };
        return ok.then_some(Service::Zoom);
    }
    if host == "teams.microsoft.com" {
        let ok = (first == "l" && parts.get(1) == Some(&"meetup-join") && has(3))
            || (first == "meet" && has(2));
        return ok.then_some(Service::Teams);
    }
    if host == "teams.live.com" {
        return (first == "meet" && has(2)).then_some(Service::Teams);
    }
    if on_domain(&host, "webex.com") {
        let ok = matches!(first, "meet" | "join" | "wbxmjs" | "webappng") && has(2)
            || path.ends_with("/j.php")
            || path.ends_with("/m.php");
        return ok.then_some(Service::Webex);
    }
    if on_domain(&host, "whereby.com") {
        const PAGES: [&str; 9] = [
            "information",
            "about",
            "blog",
            "pricing",
            "login",
            "signup",
            "embedded",
            "user",
            "dashboard",
        ];
        let room = !first.is_empty() && !PAGES.contains(&first);
        return room.then_some(Service::Whereby);
    }
    if host == "meet.jit.si" || host == "8x8.vc" {
        return has(1).then_some(Service::Jitsi);
    }
    if on_domain(&host, "around.co") {
        return (first == "r" && has(2)).then_some(Service::Around);
    }
    if host == "discord.gg" {
        return has(1).then_some(Service::Discord);
    }
    if on_domain(&host, "discord.com") {
        let ok = (first == "invite" && has(2)) || (first == "channels" && has(3));
        return ok.then_some(Service::Discord);
    }
    if on_domain(&host, "slack.com") {
        return (first == "huddle" && has(3)).then_some(Service::Slack);
    }
    if host == "gotomeet.me" || host == "meet.goto.com" {
        return has(1).then_some(Service::GoTo);
    }
    if on_domain(&host, "gotomeeting.com") {
        return ((first == "join" || first == "meet") && has(2)).then_some(Service::GoTo);
    }
    if host == "app.goto.com" {
        return (first == "meeting" && has(2)).then_some(Service::GoTo);
    }
    None
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn call(raw: Value) -> Option<(Service, String)> {
        find_call(&raw).map(|call| (call.service, call.url))
    }

    #[test]
    fn a_location_that_is_only_a_call_reads_as_the_service() {
        assert_eq!(
            place("https://teams.microsoft.com/l/meetup-join/19%3ax%40thread.v2/0"),
            "Teams"
        );
        assert_eq!(place(" https://zoom.us/j/123456789 "), "Zoom");
        for other in [
            "Room 4",
            "",
            "Room 4, https://zoom.us/j/123456789",
            "https://example.com/venue",
        ] {
            assert_eq!(place(other), other);
        }
    }

    #[test]
    fn the_video_entry_point_comes_first() {
        let raw = json!({
            "conferenceData": {"entryPoints": [
                {"entryPointType": "phone", "uri": "tel:+1-555-0100"},
                {"entryPointType": "video", "uri": "https://meet.google.com/abc-defg-hij"},
                {"entryPointType": "more", "uri": "https://tel.meet/abc-defg-hij?pin=1"},
            ]},
            "hangoutLink": "https://meet.google.com/zzz-zzzz-zzz",
            "location": "https://zoom.us/j/123456789",
        });
        assert_eq!(
            call(raw),
            Some((Service::Meet, "https://meet.google.com/abc-defg-hij".into()))
        );
    }

    #[test]
    fn a_hangout_link_is_a_call_when_there_is_no_entry_point() {
        let raw = json!({"hangoutLink": "https://meet.google.com/abc-defg-hij"});
        assert_eq!(call(raw).unwrap().0, Service::Meet);
    }

    #[test]
    fn a_video_entry_of_an_unknown_service_is_still_a_call() {
        let raw = json!({"conferenceData": {"entryPoints": [
            {"entryPointType": "video", "uri": "https://calls.example.org/room/7"}]}});
        let found = find_call(&raw).unwrap();
        assert_eq!(found.service, Service::Other);
        assert_eq!(found.join_label(), "Join call");
    }

    #[test]
    fn the_location_comes_before_the_description() {
        let raw = json!({
            "location": "Room 3, https://teams.microsoft.com/l/meetup-join/19%3ameeting_abc%40thread.v2/0",
            "description": "Or https://zoom.us/j/123456789",
        });
        assert_eq!(call(raw).unwrap().0, Service::Teams);
        let raw =
            json!({"location": "Room 3", "description": "Join https://zoom.us/j/123456789?pwd=x."});
        assert_eq!(
            call(raw),
            Some((Service::Zoom, "https://zoom.us/j/123456789?pwd=x".into()))
        );
    }

    #[test]
    fn a_description_is_read_as_html() {
        let raw = json!({"description": concat!(
            "Agenda<br>1. Plans<br><a href=\"https://us02web.zoom.us/j/81234567890?pwd=abc&amp;from=addon\">",
            "Join Zoom Meeting</a><br>Find your number: <a href=\"https://us02web.zoom.us/u/kbcdef\">here</a>")});
        assert_eq!(
            call(raw),
            Some((
                Service::Zoom,
                "https://us02web.zoom.us/j/81234567890?pwd=abc&from=addon".into()
            ))
        );
    }

    #[test]
    fn a_link_google_wrapped_in_a_redirect_is_unwrapped() {
        let raw = json!({"description": "<a href=\"https://www.google.com/url?q=https://meet.google.com/abc-defg-hij&amp;sa=D&amp;ust=1\">Meet</a>"});
        assert_eq!(
            call(raw),
            Some((Service::Meet, "https://meet.google.com/abc-defg-hij".into()))
        );
        let encoded = json!({"description": "https://www.google.com/url?q=https%3A%2F%2Fzoom.us%2Fj%2F123456789%3Fpwd%3Dabc&sa=D"});
        assert_eq!(
            call(encoded),
            Some((Service::Zoom, "https://zoom.us/j/123456789?pwd=abc".into()))
        );
    }

    #[test]
    fn every_service_is_known_by_name() {
        let cases = [
            ("https://zoom.us/j/123456789", Service::Zoom),
            ("https://acme.zoom.us/j/123456789", Service::Zoom),
            ("https://acme.zoom.us/my/sam.lee", Service::Zoom),
            ("https://acme.zoom.us/w/987654321", Service::Zoom),
            ("https://us06web.zoom.us/wc/join/123456789", Service::Zoom),
            (
                "https://teams.microsoft.com/l/meetup-join/19%3ameeting_x%40thread.v2/0?context=%7b%7d",
                Service::Teams,
            ),
            (
                "https://teams.microsoft.com/meet/123456789?p=abc",
                Service::Teams,
            ),
            (
                "https://teams.live.com/meet/9876543210?p=abc",
                Service::Teams,
            ),
            ("https://acme.webex.com/meet/sam.lee", Service::Webex),
            (
                "https://acme.webex.com/acme/j.php?MTID=m123",
                Service::Webex,
            ),
            ("https://acme.whereby.com/standup", Service::Whereby),
            ("https://whereby.com/standup", Service::Whereby),
            ("https://meet.jit.si/StandupRoom", Service::Jitsi),
            ("https://8x8.vc/acme/standup", Service::Jitsi),
            ("https://around.co/r/standup", Service::Around),
            ("https://discord.gg/abcdef", Service::Discord),
            ("https://discord.com/channels/1/2/3", Service::Discord),
            ("https://discord.com/invite/abcdef", Service::Discord),
            ("https://app.slack.com/huddle/T123/C456", Service::Slack),
            ("https://acme.slack.com/huddle/T123/C456", Service::Slack),
            ("https://gotomeet.me/samlee", Service::GoTo),
            (
                "https://global.gotomeeting.com/join/123456789",
                Service::GoTo,
            ),
            ("https://app.goto.com/meeting/123456789", Service::GoTo),
            (
                "https://meet.google.com/abc-defg-hij?authuser=1",
                Service::Meet,
            ),
            ("https://meet.google.com/lookup/standup", Service::Meet),
            ("https://g.co/meet/standup", Service::Meet),
        ];
        for (url, service) in cases {
            assert_eq!(classify(url), Some(service), "{url}");
        }
        assert_eq!(Service::Zoom.name(), "Zoom");
        let found = call_in_text("https://meet.google.com/abc-defg-hij").unwrap();
        assert_eq!(found.join_label(), "Join Google Meet");
    }

    #[test]
    fn a_page_of_a_service_is_not_a_call() {
        for url in [
            "https://zoom.us/",
            "https://zoom.us/pricing",
            "https://us02web.zoom.us/u/kbcdef",
            "https://zoom.us/j/",
            "https://support.zoom.us/hc/en-us/articles/201362193",
            "https://meet.google.com/landing",
            "https://meet.google.com/",
            "https://teams.microsoft.com/",
            "https://teams.microsoft.com/l/message/1",
            "https://www.microsoft.com/microsoft-teams/log-in",
            "https://whereby.com/information/pricing",
            "https://acme.slack.com/archives/C123",
            "https://discord.com/",
            "https://example.com/zoom.us/j/123456789",
            "https://www.google.com/search?q=zoom.us/j/123",
        ] {
            assert_eq!(classify(url), None, "{url}");
        }
    }

    #[test]
    fn a_look_alike_host_is_not_a_call() {
        for url in [
            "https://zoom.us.evil.example/j/123456789",
            "https://notzoom.us/j/123456789",
            "https://meet.google.com.evil.example/abc-defg-hij",
            "https://zoom.us@evil.example/j/123456789",
            "https://evil.example/?next=https://zoom.us/j/123456789",
            "https://evil.example:8443/j/1",
            "https://notgotomeeting.com/join/123456789",
            "https://evilgotomeeting.com/meet/1",
        ] {
            assert_eq!(call_in_text(url), None, "{url}");
        }
    }

    #[test]
    fn only_https_counts() {
        assert_eq!(call_in_text("http://zoom.us/j/123456789"), None);
        assert_eq!(call_in_text("zoom.us/j/123456789"), None);
        assert_eq!(
            call_in_text("zoommtg://zoom.us/join?confno=123456789"),
            None
        );
        let raw = json!({"hangoutLink": "http://meet.google.com/abc-defg-hij"});
        assert_eq!(find_call(&raw), None);
        let raw = json!({"conferenceData": {"entryPoints": [
            {"entryPointType": "video", "uri": "javascript:alert(1)"}]}});
        assert_eq!(find_call(&raw), None);
    }

    #[test]
    fn punctuation_around_a_link_is_not_part_of_it() {
        let found = |text: &str| call_in_text(text).map(|c| c.url);
        assert_eq!(
            found("(https://zoom.us/j/123456789)"),
            Some("https://zoom.us/j/123456789".into())
        );
        assert_eq!(
            found("Join: <https://zoom.us/j/123456789>, please"),
            Some("https://zoom.us/j/123456789".into())
        );
        assert_eq!(
            found("[Zoom](https://zoom.us/j/123456789)"),
            Some("https://zoom.us/j/123456789".into())
        );
        assert_eq!(
            found("\"https://zoom.us/j/123456789\""),
            Some("https://zoom.us/j/123456789".into())
        );
        assert_eq!(
            found("HTTPS://ZOOM.US/j/123456789!"),
            Some("HTTPS://ZOOM.US/j/123456789".into())
        );
    }

    #[test]
    fn the_first_meeting_link_wins_and_other_links_are_skipped() {
        let text = "Docs https://example.com/a and https://zoom.us/pricing then \
                    https://meet.google.com/abc-defg-hij and https://zoom.us/j/123456789";
        assert_eq!(call_in_text(text).unwrap().service, Service::Meet);
    }

    #[test]
    fn events_without_a_call_have_none() {
        assert_eq!(find_call(&json!({})), None);
        assert_eq!(
            find_call(&json!({"location": "Room 3", "description": "Bring a laptop"})),
            None
        );
        assert_eq!(
            find_call(&json!({"location": 5, "description": null})),
            None
        );
    }

    #[test]
    fn unicode_text_does_not_break_the_scan() {
        let text = "Réunion – lien : https://zoom.us/j/123456789 – à bientôt ✓";
        assert_eq!(
            call_in_text(text).map(|c| c.url),
            Some("https://zoom.us/j/123456789".into())
        );
    }
}
