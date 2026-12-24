//! The icons takt draws, as embedded SVGs.

use std::borrow::Cow;

use gpui_kit::assets::{Assets, icon_assets};
use gpui_kit::{Application, AssetSource, SharedString};

icon_assets!(
    TaktIcons,
    [
        ArrowDown,
        ArrowRight,
        ArrowUp,
        Bell,
        Calendar,
        CalendarCheck,
        CalendarDays,
        ChartNoAxesColumn,
        CalendarPlus,
        Check,
        ChevronDown,
        ChevronLeft,
        ChevronRight,
        CircleStop,
        Clock,
        CloudOff,
        Columns2,
        Copy,
        CornerDownRight,
        Ellipsis,
        ExternalLink,
        Globe,
        GripVertical,
        Hourglass,
        Keyboard,
        Link,
        List,
        ListIndentDecrease,
        ListIndentIncrease,
        ListTodo,
        MapPin,
        Maximize2,
        Monitor,
        Moon,
        Palette,
        PanelLeft,
        Pencil,
        Play,
        Plus,
        RefreshCw,
        Repeat,
        Search,
        Settings,
        Share,
        Sparkles,
        Sun,
        TextAlignStart,
        Timer,
        Trash,
        TriangleAlert,
        Undo2,
        User,
        UserPlus,
        Users,
        Video,
        X,
        Zap,
    ]
);

/// takt's icons, and the ones gpui-kit's own controls use.
struct Icons;

impl AssetSource for Icons {
    fn load(&self, path: &str) -> gpui_kit::Result<Option<Cow<'static, [u8]>>> {
        match TaktIcons.load(path)? {
            Some(icon) => Ok(Some(icon)),
            None => Assets.load(path),
        }
    }

    fn list(&self, path: &str) -> gpui_kit::Result<Vec<SharedString>> {
        let mut paths = TaktIcons.list(path)?;
        paths.extend(Assets.list(path)?);
        Ok(paths)
    }
}

/// The application, able to draw every icon the views use.
pub fn application() -> Application {
    gpui_kit::application().with_assets(Icons)
}

#[cfg(test)]
mod tests {
    // Not `super::*`: that brings in GPUI's `test` macro, which shadows `#[test]`.
    use gpui_kit::AssetSource as _;
    use gpui_kit::assets::IconName;

    use super::Icons;

    /// An icon that is not embedded is drawn as nothing, with no error.
    #[test]
    fn icons_are_embedded() {
        for icon in [
            IconName::ListTodo,
            IconName::TextAlignStart,
            IconName::PanelLeft,
            IconName::Search,
            IconName::Settings,
            // Used by gpui-kit's title bar.
            IconName::Minus,
        ] {
            let path = icon.path();
            assert!(Icons.load(&path).unwrap().is_some(), "{path}");
        }
    }
}
