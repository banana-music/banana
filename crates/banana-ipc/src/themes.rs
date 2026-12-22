//! The color themes the listener put in the themes folder, as the page gets them. The desktop has checked every value.

use serde::Serialize;
use std::collections::BTreeMap;

/// The built-in theme a color theme starts from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ThemeBase {
    Dark,
    Light,
}

/// A theme that passed every check.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Theme {
    pub id: String,
    pub name: String,
    pub author: String,
    pub version: String,
    pub base: ThemeBase,
    /// CSS variable to `#rrggbb` or `#rrggbbaa`. Only variables from the desktop's list are in here.
    pub colors: BTreeMap<&'static str, String>,
}

/// Why a folder is not offered as a theme. The page owns the wording.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ThemeProblem {
    /// The folder name is not a usable id.
    BadId,
    /// There is no `theme.json`, or Windows would not open it.
    NoFile,
    TooLarge,
    /// Not JSON, or not the fields a theme has.
    BadFile,
    /// The id in the file is not the folder's name.
    WrongId,
    /// The name, author or version is empty, too long or has characters it may not have.
    BadText,
    UnknownVariable,
    BadColor,
    /// Text would be too hard to read.
    LowContrast,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RefusedTheme {
    pub folder: String,
    pub problem: ThemeProblem,
    /// The variable or field at fault, when one is.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

/// The answer to `requestThemes`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ThemeList {
    pub themes: Vec<Theme>,
    pub refused: Vec<RefusedTheme>,
    /// The folder holds more themes than Banana reads.
    pub more: bool,
}
