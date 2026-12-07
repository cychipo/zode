use crate::prelude::*;

/// The glyph for "agents here act without asking first", drawn wherever that
/// fact is shown -- an agent's tab, a checkout's card -- so it reads the same
/// everywhere.
///
/// A bolt in the warning colour rather than a warning triangle in the error
/// colour: the triangle read as something having gone wrong, on a tab where
/// nothing has, and shouted over the tab's own label. The bolt says "runs
/// straight through" and still stands apart from every other tab mark.
pub fn permission_bypass_icon() -> Icon {
    Icon::new(IconName::BoltFilled)
        .size(IconSize::XSmall)
        .color(Color::Warning)
}
