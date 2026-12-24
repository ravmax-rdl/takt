//! Where takt keeps its files, and the OAuth client it reads from config.toml.

use std::path::{Path, PathBuf};

use chrono::{NaiveTime, Weekday};
use chrono_tz::Tz;
use serde::Deserialize;
use takt_google::OAuthClient;

use crate::free::WorkHours;
use crate::insights::WorkWeek;
use crate::view::{ViewKind, parse_weekday};

pub const EXAMPLE: &str = "[google]\nclient_id = \"<your id>.apps.googleusercontent.com\"\nclient_secret = \"<your secret>\"\n";

#[derive(Debug, Clone)]
pub struct Paths {
    pub config_file: PathBuf,
    pub db_file: PathBuf,
    pub log_dir: PathBuf,
}

impl Paths {
    /// `%APPDATA%\takt\config\config.toml` and `%LOCALAPPDATA%\takt\data\...` on Windows.
    pub fn discover() -> Option<Self> {
        let dirs = directories::ProjectDirs::from("", "", "takt")?;
        Some(Self {
            config_file: dirs.config_dir().join("config.toml"),
            db_file: dirs.data_local_dir().join("takt.sqlite3"),
            log_dir: dirs.data_local_dir().join("logs"),
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConfigState {
    Missing,
    Invalid(String),
    Ready(OAuthClient),
}

#[derive(Deserialize)]
struct File {
    google: GoogleSection,
}

#[derive(Deserialize)]
struct GoogleSection {
    client_id: String,
    client_secret: String,
}

pub fn load(path: &Path) -> ConfigState {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return ConfigState::Missing,
        Err(e) => return ConfigState::Invalid(e.to_string()),
    };
    match toml::from_str::<File>(&text) {
        Ok(file) => {
            let (id, secret) = (
                file.google.client_id.trim(),
                file.google.client_secret.trim(),
            );
            if id.is_empty() || secret.is_empty() {
                ConfigState::Invalid("client_id and client_secret must both be set".into())
            } else if id.contains("<your") || secret.contains("<your") {
                ConfigState::Invalid(
                    "replace the placeholder client_id/client_secret in config.toml".into(),
                )
            } else {
                ConfigState::Ready(OAuthClient {
                    client_id: id.to_owned(),
                    client_secret: secret.to_owned(),
                })
            }
        }
        Err(e) => ConfigState::Invalid(e.to_string()),
    }
}

/// The optional `[view]` section of config.toml.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ViewSettings {
    /// The view takt opens in.
    pub default_view: ViewKind,
    /// Shown instead of the OS time zone.
    pub time_zone: Option<Tz>,
    /// A second column of hour labels in the day and week views.
    pub secondary_time_zone: Option<Tz>,
    /// Overrides the Google account's "week starts on" setting.
    pub week_start: Option<Weekday>,
    /// The working hours the insights panel counts free time in.
    pub work: WorkWeek,
}

#[derive(Deserialize, Default)]
struct ViewFile {
    #[serde(default)]
    view: ViewSection,
    #[serde(default)]
    work: WorkSection,
}

/// `[work]`, the working day that insights, planning and sharing free time go
/// by: `start = "09:00"`, `end = "17:30"` and
/// `days = ["mon", "tue", "wed", "thu", "fri"]`.
#[derive(Deserialize, Default)]
struct WorkSection {
    // Any value: a mistake here must not cost the other settings.
    start: Option<toml::Value>,
    end: Option<toml::Value>,
    days: Option<toml::Value>,
}

#[derive(Deserialize, Default)]
struct ViewSection {
    // Any type is accepted here, so one wrong value skips only itself.
    default: Option<toml::Value>,
    time_zone: Option<toml::Value>,
    secondary_time_zone: Option<toml::Value>,
    week_start: Option<toml::Value>,
}

/// Reads `[view]`. A missing file or section gives the defaults; a value
/// takt cannot read is logged and skipped, so a typo never blocks startup.
pub fn load_view_settings(path: &Path) -> ViewSettings {
    let Ok(text) = std::fs::read_to_string(path) else {
        return ViewSettings::default();
    };
    match toml::from_str::<ViewFile>(&text) {
        Ok(file) => ViewSettings {
            work: WorkWeek::from(&work_hours(&file.work)),
            ..view_settings(file.view)
        },
        Err(error) => {
            tracing::warn!(%error, "cannot read [view] from config.toml");
            ViewSettings::default()
        }
    }
}

fn work_hours(section: &WorkSection) -> WorkHours {
    let usual = WorkHours::default();
    let time = |key: &str, value: &Option<toml::Value>, usual: NaiveTime| {
        let Some(value) = value else {
            return usual;
        };
        value
            .as_str()
            .and_then(crate::entry::parse_time)
            .unwrap_or_else(|| {
                tracing::warn!(key, %value, "ignoring an unreadable [work] time");
                usual
            })
    };
    let mut start = time("start", &section.start, usual.start);
    let mut end = time("end", &section.end, usual.end);
    // Hours that end before they start would hold no time at all.
    if end <= start {
        tracing::warn!("ignoring [work] start and end: the day ends first");
        (start, end) = (usual.start, usual.end);
    }
    let days = section.days.as_ref().and_then(|names| {
        let days: Option<Vec<Weekday>> = names.as_array().and_then(|names| {
            names
                .iter()
                .map(|name| parse_weekday(name.as_str()?))
                .collect()
        });
        let days = days.filter(|days| !days.is_empty());
        if days.is_none() {
            tracing::warn!(value = %names, "ignoring an unreadable [work] days");
        }
        days
    });
    WorkHours {
        start,
        end,
        days: days.unwrap_or(usual.days),
    }
}

fn view_settings(section: ViewSection) -> ViewSettings {
    fn read<T>(
        key: &str,
        value: Option<toml::Value>,
        parse: impl Fn(&str) -> Option<T>,
    ) -> Option<T> {
        let value = value?;
        let parsed = value.as_str().and_then(parse);
        if parsed.is_none() {
            tracing::warn!(key, %value, "ignoring an unreadable [view] setting");
        }
        parsed
    }
    let zone = |name: &str| name.trim().parse::<Tz>().ok();
    ViewSettings {
        default_view: read("default", section.default, ViewKind::parse).unwrap_or_default(),
        time_zone: read("time_zone", section.time_zone, zone),
        secondary_time_zone: read("secondary_time_zone", section.secondary_time_zone, zone),
        week_start: read("week_start", section.week_start, parse_weekday),
        work: WorkWeek::default(),
    }
}

/// The optional `[reminders]` section of config.toml.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReminderSettings {
    /// Show Google's popup reminders as OS notifications.
    pub enabled: bool,
    /// A tray icon with Open, New event, Sync now and Quit.
    pub tray: bool,
    /// Closing the window keeps takt running in the tray, so reminders still
    /// arrive. Only applies where the tray is available and `tray` is on.
    pub close_to_tray: bool,
    /// How long after its time a reminder may still be shown, in minutes.
    pub late_minutes: u32,
}

impl Default for ReminderSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            tray: true,
            close_to_tray: true,
            late_minutes: 15,
        }
    }
}

#[derive(Deserialize, Default)]
struct ReminderFile {
    #[serde(default)]
    reminders: ReminderSection,
}

#[derive(Deserialize, Default)]
struct ReminderSection {
    enabled: Option<bool>,
    tray: Option<bool>,
    close_to_tray: Option<bool>,
    late_minutes: Option<u32>,
}

/// Reads `[reminders]`. A missing file or section gives the defaults; a value
/// of the wrong type is logged and the defaults are used.
pub fn load_reminder_settings(path: &Path) -> ReminderSettings {
    let Ok(text) = std::fs::read_to_string(path) else {
        return ReminderSettings::default();
    };
    match toml::from_str::<ReminderFile>(&text) {
        Ok(file) => {
            let (section, default) = (file.reminders, ReminderSettings::default());
            ReminderSettings {
                enabled: section.enabled.unwrap_or(default.enabled),
                tray: section.tray.unwrap_or(default.tray),
                close_to_tray: section.close_to_tray.unwrap_or(default.close_to_tray),
                // Over a day makes no sense, and 0 would never show a late one.
                late_minutes: section
                    .late_minutes
                    .unwrap_or(default.late_minutes)
                    .min(24 * 60),
            }
        }
        Err(error) => {
            tracing::warn!(%error, "cannot read [reminders] from config.toml");
            ReminderSettings::default()
        }
    }
}

/// The optional `[time]` section of config.toml.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TimeSettings {
    /// Tracked times are moved to the nearest multiple of this many minutes
    /// when they are added to a calendar. 0 keeps them exact.
    pub round_minutes: u32,
    /// Minutes without input, while a timer runs, after which takt asks what
    /// to do with the time away. 0 turns the question off.
    pub idle_minutes: u32,
}

impl Default for TimeSettings {
    fn default() -> Self {
        Self {
            round_minutes: 5,
            idle_minutes: 10,
        }
    }
}

#[derive(Deserialize, Default)]
struct TimeFile {
    #[serde(default)]
    time: TimeSection,
}

#[derive(Deserialize, Default)]
struct TimeSection {
    round_minutes: Option<u32>,
    idle_minutes: Option<u32>,
}

/// Reads `[time]`. A missing file or section gives the defaults; a value of
/// the wrong type is logged and the defaults are used.
pub fn load_time_settings(path: &Path) -> TimeSettings {
    let Ok(text) = std::fs::read_to_string(path) else {
        return TimeSettings::default();
    };
    match toml::from_str::<TimeFile>(&text) {
        Ok(file) => {
            let (section, default) = (file.time, TimeSettings::default());
            TimeSettings {
                // Past two hours a step stops being rounding.
                round_minutes: section
                    .round_minutes
                    .unwrap_or(default.round_minutes)
                    .min(120),
                idle_minutes: section
                    .idle_minutes
                    .unwrap_or(default.idle_minutes)
                    .min(24 * 60),
            }
        }
        Err(error) => {
            tracing::warn!(%error, "cannot read [time] from config.toml");
            TimeSettings::default()
        }
    }
}

/// The optional `[plan]` section of config.toml, and `[work]`: when there is
/// time to plan tasks into, and how long they take.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlanSettings {
    pub hours: WorkHours,
    /// How long a task with no estimate takes.
    pub block_minutes: u32,
    /// Kept free around events and between planned blocks.
    pub break_minutes: u32,
    /// The longest a single block gets.
    pub max_minutes: u32,
}

impl Default for PlanSettings {
    fn default() -> Self {
        Self {
            hours: WorkHours::default(),
            block_minutes: 30,
            break_minutes: 5,
            max_minutes: 120,
        }
    }
}

#[derive(Deserialize, Default)]
struct PlanFile {
    #[serde(default)]
    plan: PlanSection,
    #[serde(default)]
    work: WorkSection,
}

#[derive(Deserialize, Default)]
struct PlanSection {
    // Any value: a mistake here must not cost the other settings.
    block_minutes: Option<toml::Value>,
    break_minutes: Option<toml::Value>,
    max_minutes: Option<toml::Value>,
}

/// Reads `[plan]` and `[work]`. A missing file or section gives the defaults; a value
/// takt cannot read is logged and its default used, so a typo never blocks
/// startup.
pub fn load_plan_settings(path: &Path) -> PlanSettings {
    let Ok(text) = std::fs::read_to_string(path) else {
        return PlanSettings::default();
    };
    match toml::from_str::<PlanFile>(&text) {
        Ok(file) => plan_settings(&file.plan, work_hours(&file.work)),
        Err(error) => {
            tracing::warn!(%error, "cannot read [plan] from config.toml");
            PlanSettings::default()
        }
    }
}

fn plan_settings(section: &PlanSection, hours: WorkHours) -> PlanSettings {
    let usual = PlanSettings::default();
    let minutes = |key: &str, value: &Option<toml::Value>, usual: u32| {
        let Some(value) = value else {
            return usual;
        };
        value
            .as_integer()
            .and_then(|minutes| u32::try_from(minutes).ok())
            .unwrap_or_else(|| {
                tracing::warn!(key, %value, "ignoring an unreadable [plan] setting");
                usual
            })
    };
    PlanSettings {
        hours,
        block_minutes: minutes("block_minutes", &section.block_minutes, usual.block_minutes)
            .clamp(5, 8 * 60),
        break_minutes: minutes("break_minutes", &section.break_minutes, usual.break_minutes)
            .min(60),
        max_minutes: minutes("max_minutes", &section.max_minutes, usual.max_minutes)
            .clamp(25, 12 * 60),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(text: &str) -> (tempfile::TempDir, std::path::PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        std::fs::write(&path, text).unwrap();
        (dir, path)
    }

    #[test]
    fn missing_file_is_missing() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(load(&dir.path().join("config.toml")), ConfigState::Missing);
    }

    #[test]
    fn valid_file_is_ready() {
        let (_dir, path) = write(
            "[google]\nclient_id = \" id.apps.googleusercontent.com \"\nclient_secret = \"s3cret\"\n",
        );
        assert_eq!(
            load(&path),
            ConfigState::Ready(OAuthClient {
                client_id: "id.apps.googleusercontent.com".into(),
                client_secret: "s3cret".into()
            })
        );
    }

    #[test]
    fn empty_values_are_invalid() {
        let (_dir, path) = write("[google]\nclient_id = \"\"\nclient_secret = \"x\"\n");
        assert!(matches!(load(&path), ConfigState::Invalid(_)));
    }

    #[test]
    fn malformed_toml_is_invalid() {
        let (_dir, path) = write("[google\nclient_id = ");
        assert!(matches!(load(&path), ConfigState::Invalid(_)));
    }

    #[test]
    fn example_placeholders_are_invalid() {
        let (_dir, path) = write(EXAMPLE);
        assert_eq!(
            load(&path),
            ConfigState::Invalid(
                "replace the placeholder client_id/client_secret in config.toml".into()
            )
        );
    }

    #[test]
    fn missing_google_section_is_invalid() {
        let (_dir, path) = write("[other]\nkey = 1\n");
        assert!(matches!(load(&path), ConfigState::Invalid(_)));
    }

    #[test]
    fn directory_at_config_path_is_invalid() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        std::fs::create_dir(&path).unwrap();
        assert!(matches!(load(&path), ConfigState::Invalid(_)));
    }

    #[test]
    fn view_settings_default_without_a_section() {
        let (_dir, path) = write(
            "[google]
client_id = \"a\"
client_secret = \"b\"
",
        );
        assert_eq!(load_view_settings(&path), ViewSettings::default());
        assert_eq!(ViewSettings::default().default_view, ViewKind::Week);
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(
            load_view_settings(&dir.path().join("config.toml")),
            ViewSettings::default()
        );
    }

    #[test]
    fn view_settings_are_read() {
        let (_dir, path) = write(
            "[view]
default = \"month\"
time_zone = \"Europe/Berlin\"
             secondary_time_zone = \"America/New_York\"
week_start = \"sunday\"
",
        );
        assert_eq!(
            load_view_settings(&path),
            ViewSettings {
                default_view: ViewKind::Month,
                time_zone: Some(Tz::Europe__Berlin),
                secondary_time_zone: Some(Tz::America__New_York),
                week_start: Some(Weekday::Sun),
                ..ViewSettings::default()
            }
        );
    }

    #[test]
    fn working_hours_are_read_and_a_typo_keeps_the_usual() {
        let both = |text: &str| {
            let (_dir, path) = write(text);
            let (view, plan) = (load_view_settings(&path), load_plan_settings(&path));
            // One setting for the insights and the planner.
            assert_eq!(view.work, WorkWeek::from(&plan.hours), "{text}");
            (view, plan)
        };
        let usual = WorkWeek::default();
        assert_eq!(usual, WorkWeek::from(&WorkHours::default()));

        let (view, plan) = both(
            "[work]\nstart = \"8:30\"\nend = \"16:00\"\ndays = [\"mon\", \"tuesday\", \"Sat\"]\n",
        );
        assert_eq!((view.work.start, view.work.end), (8 * 60 + 30, 16 * 60));
        assert_eq!(
            view.work.days,
            [true, true, false, false, false, true, false]
        );
        assert_eq!(plan.hours.days, [Weekday::Mon, Weekday::Tue, Weekday::Sat]);

        let (view, _) =
            both("[work]\nstart = \"soon\"\nend = \"18:00\"\ndays = [\"mon\", \"someday\"]\n");
        assert_eq!((view.work.start, view.work.end), (9 * 60, 18 * 60));
        assert_eq!(view.work.days, usual.days);

        // Other kinds of value are ignored as well, and cost nothing else.
        let (view, plan) = both(
            "[view]\ndefault = \"month\"\n[work]\ndays = \"mon\"\nstart = 9\n[plan]\nblock_minutes = 45\n",
        );
        assert_eq!(view.default_view, ViewKind::Month);
        assert_eq!(view.work, usual);
        assert_eq!(plan.block_minutes, 45);

        // A day that ends before it starts is not a day, and a week without
        // days is not a week.
        for text in ["start = \"18:00\"\nend = \"09:00\"", "days = []"] {
            assert_eq!(both(&format!("[work]\n{text}\n")).0.work, usual);
        }
    }

    #[test]
    fn unreadable_view_values_are_skipped() {
        let (_dir, path) = write(
            "[view]
default = \"year\"
time_zone = \"Mars/Olympus\"
week_start = \"monday\"
",
        );
        assert_eq!(
            load_view_settings(&path),
            ViewSettings {
                week_start: Some(Weekday::Mon),
                ..ViewSettings::default()
            }
        );
    }

    #[test]
    fn a_view_value_of_the_wrong_type_skips_only_itself() {
        let (_dir, path) = write("[view]\ndefault = 3\ntime_zone = \"Europe/Berlin\"\n");
        assert_eq!(
            load_view_settings(&path),
            ViewSettings {
                time_zone: Some(Tz::Europe__Berlin),
                ..ViewSettings::default()
            }
        );
    }

    #[test]
    fn reminder_settings_default_to_on() {
        let dir = tempfile::tempdir().unwrap();
        let defaults = load_reminder_settings(&dir.path().join("config.toml"));
        assert_eq!(defaults, ReminderSettings::default());
        assert!(defaults.enabled && defaults.tray && defaults.close_to_tray);
        assert_eq!(defaults.late_minutes, 15);
        let (_dir, path) = write("[google]\nclient_id = \"a\"\nclient_secret = \"b\"\n");
        assert_eq!(load_reminder_settings(&path), ReminderSettings::default());
    }

    #[test]
    fn reminder_settings_are_read() {
        let (_dir, path) =
            write("[reminders]\nenabled = false\nclose_to_tray = false\nlate_minutes = 5\n");
        assert_eq!(
            load_reminder_settings(&path),
            ReminderSettings {
                enabled: false,
                tray: true,
                close_to_tray: false,
                late_minutes: 5,
            }
        );
    }

    #[test]
    fn time_settings_are_read_with_limits() {
        let (_dir, path) = write("");
        assert_eq!(load_time_settings(&path), TimeSettings::default());
        let (_dir, path) = write("[time]\nround_minutes = 0\nidle_minutes = 3\n");
        assert_eq!(
            load_time_settings(&path),
            TimeSettings {
                round_minutes: 0,
                idle_minutes: 3
            }
        );
        let (_dir, path) = write("[time]\nround_minutes = 1000\n");
        assert_eq!(load_time_settings(&path).round_minutes, 120);
        let (_dir, path) = write("[time]\nround_minutes = \"five\"\n");
        assert_eq!(load_time_settings(&path), TimeSettings::default());
    }

    #[test]
    fn plan_settings_default_to_a_working_week() {
        let dir = tempfile::tempdir().unwrap();
        let defaults = load_plan_settings(&dir.path().join("config.toml"));
        assert_eq!(defaults, PlanSettings::default());
        assert_eq!(defaults.hours.start.to_string(), "09:00:00");
        assert_eq!(defaults.hours.end.to_string(), "17:30:00");
        assert_eq!(defaults.hours.days.len(), 5);
        assert_eq!(
            (
                defaults.block_minutes,
                defaults.break_minutes,
                defaults.max_minutes
            ),
            (30, 5, 120)
        );
    }

    #[test]
    fn plan_settings_are_read() {
        let (_dir, path) =
            write("[plan]\nblock_minutes = 45\nbreak_minutes = 10\nmax_minutes = 90\n");
        let settings = load_plan_settings(&path);
        assert_eq!(
            (
                settings.block_minutes,
                settings.break_minutes,
                settings.max_minutes
            ),
            (45, 10, 90)
        );
    }

    #[test]
    fn unreadable_plan_settings_fall_back_one_by_one() {
        let (_dir, path) =
            write("[plan]\nblock_minutes = 1\nbreak_minutes = -5\nmax_minutes = 99999\n");
        let settings = load_plan_settings(&path);
        let default = PlanSettings::default();
        assert_eq!(settings.break_minutes, default.break_minutes);
        assert_eq!(settings.block_minutes, 5, "kept in range");
        assert_eq!(settings.max_minutes, 12 * 60);
        let (_dir, path) = write("[plan]\nblock_minutes = \"half an hour\"\n");
        assert_eq!(load_plan_settings(&path), default);
    }

    #[test]
    fn unreadable_reminder_settings_give_the_defaults() {
        let (_dir, path) = write("[reminders]\nenabled = \"yes\"\n");
        assert_eq!(load_reminder_settings(&path), ReminderSettings::default());
        let (_dir, path) = write("[reminders]\nlate_minutes = 100000\n");
        assert_eq!(load_reminder_settings(&path).late_minutes, 24 * 60);
    }
}
