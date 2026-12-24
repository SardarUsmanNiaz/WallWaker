//! The only place the product name appears in code.

/// Shown to people: window titles, tray tooltip, menus.
pub const NAME: &str = "WallCraft";
/// Used for folders, pipes and registry values. Never shown, so it can outlive a rename.
pub const SLUG: &str = "lw-desktop";
