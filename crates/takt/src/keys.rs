use gpui_kit::base::actions::SelectDown;
use gpui_kit::{App, KeyBinding};

gpui_kit::actions!(
    takt,
    [
        JumpToToday,
        SyncNow,
        CloseDetail,
        PreviousRow,
        NextPeriod,
        PreviousPeriod,
        NextDay,
        PreviousDay,
        GridUp,
        GridDown,
        NextEvent,
        PreviousEvent,
        OpenSelected,
        ShowDay,
        ShowWeek,
        ShowMonth,
        ShowAgenda,
        NewEvent,
        EditEvent,
        DeleteEvent,
        SaveEdit,
        CancelEdit,
        ScopeThis,
        ScopeFollowing,
        ScopeAll,
        ScopeConfirm,
        ScopeNext,
        ScopePrevious,
        OpenPalette,
        OpenSettings,
        ToggleSidebar,
        CloseSettings,
        OpenShortcuts,
        DuplicateEvent,
        CopyEvent,
        ZoomIn,
        ZoomOut,
        ZoomReset,
        ToggleInsights,
        InsightsPreviousYear,
        InsightsNextYear,
        JoinCall,
        OpenUpNext,
        Undo,
        UpNextClose,
        UpNextNext,
        UpNextPrevious,
        UpNextOpen,
        NewEventInEditor,
        ComposerAccept,
        ComposerNext,
        ComposerPrevious,
        ComposerSwitch,
        ComposerExpand,
        ComposerDate,
        ComposerTime,
        ComposerLength,
        ComposerRepeat,
        ComposerCalendar,
        ComposerReminder,
        ToggleTimer,
        ToggleCompare,
        ToggleTimesheet,
        PlanDay,
        ShareFree,
        PlannerConfirm,
        PlannerCancel,
        PlannerNext,
        PlannerPrevious,
        PlannerToggle,
        PlannerRemove,
        PlannerEarlier,
        PlannerLater
    ]
);

/// Key context set on the main view.
pub const CONTEXT: &str = "Takt";
/// Key context of the day, week and month grids, inside [`CONTEXT`].
pub const GRID_CONTEXT: &str = "Grid";
/// Key context of the event editor. It is beside [`CONTEXT`], not inside it,
/// so the main view's single-letter keys do not fire while typing.
pub const EDITOR_CONTEXT: &str = "Editor";

/// Key context of the prompt that asks which events of a series to change.
pub const SCOPE_CONTEXT: &str = "ScopePrompt";

/// Key context of the "up next" card under the title bar's pill.
pub const UP_NEXT_CONTEXT: &str = "UpNext";

/// Key context of the quick-add card (`C`), which covers the main view.
pub const COMPOSER_CONTEXT: &str = "Composer";

/// Key context of the settings, which cover the main view.
pub const SETTINGS_CONTEXT: &str = "Settings";

/// Key context of the timesheet, beside [`CONTEXT`].
pub const TIMESHEET_CONTEXT: &str = "Timesheet";
/// The timesheet while an entry is changed in it: its inputs are inside, so
/// no single letter may be bound here.
pub const TIMESHEET_EDIT_CONTEXT: &str = "TimesheetEdit";

/// What the shortcuts sheet lists: each group's name, then chords (with a
/// space between the keys of one, or between two that do the same) and what
/// they do. A key bound below or in the tasks panel belongs here too.
pub const SHEET: &[(&str, &[(&str, &str)])] = &[
    (
        "Go",
        &[
            ("D W M A", "Day, week, month, agenda"),
            ("T", "Today"),
            ("J K", "Next, previous period"),
            ("← →", "Previous, next day"),
            ("↑ ↓", "Events of the day; weeks in the month"),
            ("Tab", "Next event"),
            ("Enter", "Open the event, or the day"),
            ("Esc", "Close, then clear the selection"),
        ],
    ),
    (
        "Events",
        &[
            ("C", "New event, written as a line"),
            ("Shift C", "New event in the editor"),
            ("E", "Edit"),
            ("O", "Join the call"),
            ("I", "Today at a glance"),
            ("Ctrl Z", "Undo the last change"),
            ("Ctrl D", "Duplicate"),
            ("Ctrl C", "Copy as text"),
            ("Del", "Delete"),
            ("Ctrl Enter", "Save in the editor"),
        ],
    ),
    (
        "Quick add",
        &[
            ("Enter", "Create"),
            ("Tab", "Take the first suggestion, or finish a word"),
            ("Ctrl Tab", "Event or task"),
            ("Ctrl E", "Open the full editor"),
            ("Alt D", "Day"),
            ("Alt T", "Time"),
            ("Alt L", "Length"),
            ("Alt R", "Repeat"),
            ("Alt C", "Calendar or list"),
            ("Alt M", "Reminder"),
        ],
    ),
    (
        "Plan",
        &[
            ("Shift P", "Plan my day"),
            ("F", "Share free time"),
            ("Enter", "Add the plan, or copy the text"),
            ("Tab", "Next proposal or free slot"),
            ("Space", "Take or leave a free slot"),
            ("Alt ↑ ↓", "Move a proposal by 15 minutes"),
            ("Del", "Drop a proposal"),
            ("Esc", "Leave plan or share"),
        ],
    ),
    (
        "takt",
        &[
            ("Ctrl K", "Search and commands"),
            ("Ctrl B", "Sidebar"),
            ("G", "Tasks"),
            ("Shift I", "Insights: where the time goes"),
            ("[ ]", "Insights: previous, next year"),
            ("Ctrl + −", "Taller, shorter hours"),
            ("Ctrl 0", "Usual hour height"),
            ("Ctrl R", "Sync now"),
            ("Ctrl ,", "Settings"),
            ("?", "This sheet"),
        ],
    ),
    (
        "Time",
        &[
            ("S", "Start or stop the timer"),
            ("Shift T", "Timesheet"),
            ("Y", "Plan beside tracked time"),
            ("Del", "Delete the tracked block selected"),
        ],
    ),
    (
        "Tasks",
        &[
            ("J K", "Next, previous task"),
            ("Space", "Complete"),
            ("S", "Track the task"),
            ("A", "Add"),
            ("E", "Edit"),
            ("Alt ↑ ↓", "Move up, down"),
            ("Tab", "Make a subtask"),
            ("Del", "Delete, pressed twice"),
            ("B", "Block time for the task"),
        ],
    ),
];

pub fn bind(cx: &mut App) {
    crate::ui::tasks_panel::bind(cx);
    let grid = Some("Takt > Grid");
    cx.bind_keys([
        // Everywhere, also while typing.
        KeyBinding::new("secondary-k", OpenPalette, None),
        KeyBinding::new("secondary-,", OpenSettings, None),
        KeyBinding::new("secondary-b", ToggleSidebar, None),
        KeyBinding::new("escape", CloseSettings, Some(SETTINGS_CONTEXT)),
        KeyBinding::new("escape", CloseSettings, Some(TIMESHEET_CONTEXT)),
        KeyBinding::new("escape", CloseSettings, Some(TIMESHEET_EDIT_CONTEXT)),
        KeyBinding::new("shift-t", ToggleTimesheet, Some(TIMESHEET_CONTEXT)),
        // Everywhere in the main view.
        KeyBinding::new("t", JumpToToday, Some(CONTEXT)),
        KeyBinding::new("secondary-r", SyncNow, Some(CONTEXT)),
        KeyBinding::new("escape", CloseDetail, Some(CONTEXT)),
        KeyBinding::new("d", ShowDay, Some(CONTEXT)),
        KeyBinding::new("1", ShowDay, Some(CONTEXT)),
        KeyBinding::new("w", ShowWeek, Some(CONTEXT)),
        KeyBinding::new("2", ShowWeek, Some(CONTEXT)),
        KeyBinding::new("m", ShowMonth, Some(CONTEXT)),
        KeyBinding::new("3", ShowMonth, Some(CONTEXT)),
        KeyBinding::new("a", ShowAgenda, Some(CONTEXT)),
        KeyBinding::new("4", ShowAgenda, Some(CONTEXT)),
        KeyBinding::new("c", NewEvent, Some(CONTEXT)),
        KeyBinding::new("shift-c", NewEventInEditor, Some(CONTEXT)),
        KeyBinding::new("e", EditEvent, Some(CONTEXT)),
        KeyBinding::new("o", JoinCall, Some(CONTEXT)),
        KeyBinding::new("i", OpenUpNext, Some(CONTEXT)),
        KeyBinding::new("secondary-z", Undo, Some(CONTEXT)),
        // A block made from the tasks panel is taken back there too.
        KeyBinding::new(
            "secondary-z",
            Undo,
            Some(crate::ui::tasks_panel::TASKS_LIST_CONTEXT),
        ),
        // The card under the title bar's pill.
        KeyBinding::new("escape", UpNextClose, Some(UP_NEXT_CONTEXT)),
        KeyBinding::new("i", UpNextClose, Some(UP_NEXT_CONTEXT)),
        KeyBinding::new("down", UpNextNext, Some(UP_NEXT_CONTEXT)),
        KeyBinding::new("j", UpNextNext, Some(UP_NEXT_CONTEXT)),
        KeyBinding::new("up", UpNextPrevious, Some(UP_NEXT_CONTEXT)),
        KeyBinding::new("k", UpNextPrevious, Some(UP_NEXT_CONTEXT)),
        KeyBinding::new("enter", UpNextOpen, Some(UP_NEXT_CONTEXT)),
        KeyBinding::new("o", JoinCall, Some(UP_NEXT_CONTEXT)),
        KeyBinding::new("secondary-d", DuplicateEvent, Some(CONTEXT)),
        KeyBinding::new("secondary-c", CopyEvent, Some(CONTEXT)),
        KeyBinding::new("shift-i", ToggleInsights, Some(CONTEXT)),
        KeyBinding::new("[", InsightsPreviousYear, Some(CONTEXT)),
        KeyBinding::new("]", InsightsNextYear, Some(CONTEXT)),
        KeyBinding::new("?", OpenShortcuts, Some(CONTEXT)),
        KeyBinding::new("shift-/", OpenShortcuts, Some(CONTEXT)),
        KeyBinding::new("?", OpenShortcuts, Some(SETTINGS_CONTEXT)),
        KeyBinding::new("secondary-=", ZoomIn, Some(CONTEXT)),
        KeyBinding::new("secondary-+", ZoomIn, Some(CONTEXT)),
        KeyBinding::new("secondary--", ZoomOut, Some(CONTEXT)),
        KeyBinding::new("secondary-0", ZoomReset, Some(CONTEXT)),
        // Tracked time. The timer's key also works in the tasks panel, where
        // it tracks the task selected.
        KeyBinding::new("s", ToggleTimer, Some(CONTEXT)),
        KeyBinding::new(
            "s",
            ToggleTimer,
            Some(crate::ui::tasks_panel::TASKS_LIST_CONTEXT),
        ),
        KeyBinding::new("y", ToggleCompare, Some(CONTEXT)),
        KeyBinding::new("shift-t", ToggleTimesheet, Some(CONTEXT)),
        KeyBinding::new(
            "shift-t",
            ToggleTimesheet,
            Some(crate::ui::tasks_panel::TASKS_LIST_CONTEXT),
        ),
        KeyBinding::new("delete", DeleteEvent, Some(CONTEXT)),
        KeyBinding::new("backspace", DeleteEvent, Some(CONTEXT)),
        // The editor. A focused input has its own Escape and Enter bindings,
        // which the editor also listens for.
        KeyBinding::new("escape", CancelEdit, Some(EDITOR_CONTEXT)),
        KeyBinding::new("secondary-enter", SaveEdit, Some(EDITOR_CONTEXT)),
        KeyBinding::new("secondary-s", SaveEdit, Some(EDITOR_CONTEXT)),
        // The quick-add card. Its input has its own Tab, Up and Down.
        KeyBinding::new("tab", ComposerAccept, Some("Composer > Input")),
        KeyBinding::new("down", ComposerNext, Some("Composer > Input")),
        KeyBinding::new("up", ComposerPrevious, Some("Composer > Input")),
        KeyBinding::new("ctrl-tab", ComposerSwitch, Some(COMPOSER_CONTEXT)),
        KeyBinding::new("secondary-e", ComposerExpand, Some(COMPOSER_CONTEXT)),
        KeyBinding::new("alt-d", ComposerDate, Some(COMPOSER_CONTEXT)),
        KeyBinding::new("alt-t", ComposerTime, Some(COMPOSER_CONTEXT)),
        KeyBinding::new("alt-l", ComposerLength, Some(COMPOSER_CONTEXT)),
        KeyBinding::new("alt-r", ComposerRepeat, Some(COMPOSER_CONTEXT)),
        KeyBinding::new("alt-c", ComposerCalendar, Some(COMPOSER_CONTEXT)),
        KeyBinding::new("alt-m", ComposerReminder, Some(COMPOSER_CONTEXT)),
        // The scope prompt. The digits always mean the same scope, whether
        // or not all three are listed.
        KeyBinding::new("1", ScopeThis, Some(SCOPE_CONTEXT)),
        KeyBinding::new("2", ScopeFollowing, Some(SCOPE_CONTEXT)),
        KeyBinding::new("3", ScopeAll, Some(SCOPE_CONTEXT)),
        KeyBinding::new("enter", ScopeConfirm, Some(SCOPE_CONTEXT)),
        KeyBinding::new("down", ScopeNext, Some(SCOPE_CONTEXT)),
        KeyBinding::new("up", ScopePrevious, Some(SCOPE_CONTEXT)),
        KeyBinding::new("shift-p", PlanDay, Some(CONTEXT)),
        KeyBinding::new("f", ShareFree, Some(CONTEXT)),
        KeyBinding::new("n", NextPeriod, Some(CONTEXT)),
        KeyBinding::new("p", PreviousPeriod, Some(CONTEXT)),
        // The agenda list. `k` goes through the main view so it can load
        // earlier days at the top; in a grid the same action steps back.
        KeyBinding::new("j", SelectDown, Some("List")),
        KeyBinding::new("k", PreviousRow, Some(CONTEXT)),
        // The list's own escape (Cancel) would clear the selection; this
        // deeper binding wins while the list is focused.
        KeyBinding::new("escape", CloseDetail, Some("Takt > List")),
        // The day, week and month grids.
        KeyBinding::new("j", NextPeriod, grid),
        KeyBinding::new("pagedown", NextPeriod, grid),
        KeyBinding::new("pageup", PreviousPeriod, grid),
        KeyBinding::new("left", PreviousDay, grid),
        KeyBinding::new("h", PreviousDay, grid),
        KeyBinding::new("right", NextDay, grid),
        KeyBinding::new("l", NextDay, grid),
        KeyBinding::new("up", GridUp, grid),
        KeyBinding::new("down", GridDown, grid),
        KeyBinding::new("tab", NextEvent, grid),
        KeyBinding::new("shift-tab", PreviousEvent, grid),
        KeyBinding::new("enter", OpenSelected, grid),
        // While plan or share is on: after the keys above, so they win.
        KeyBinding::new(
            "escape",
            PlannerCancel,
            Some(crate::ui::planner::MODE_CONTEXT),
        ),
        KeyBinding::new(
            "enter",
            PlannerConfirm,
            Some(crate::ui::planner::MODE_CONTEXT),
        ),
    ]);
    // Moving through what plan and share show, by key.
    let mode = Some(crate::ui::planner::MODE_CONTEXT);
    cx.bind_keys([
        KeyBinding::new("tab", PlannerNext, mode),
        KeyBinding::new("shift-tab", PlannerPrevious, mode),
        KeyBinding::new("space", PlannerToggle, mode),
        KeyBinding::new("delete", PlannerRemove, mode),
        KeyBinding::new("backspace", PlannerRemove, mode),
        KeyBinding::new("alt-up", PlannerEarlier, mode),
        KeyBinding::new("alt-down", PlannerLater, mode),
    ]);
}
