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
    /// A color would be too hard to see.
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

/// Whether the theme gallery's list is there.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum GalleryStatus {
    Loading,
    Ready,
    /// Nothing came back from GitHub, or it would not answer.
    Unreachable,
    /// The answer was not a list of themes.
    Failed,
    /// The list is in a form only a newer Banana reads.
    Newer,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum GalleryState {
    /// Not installed.
    Available,
    Installed,
    /// Installed, and the gallery has a later version.
    Update,
    /// The themes folder has one of the listener's own with this id, which is left alone.
    Own,
    /// It does not pass Banana's checks.
    Broken,
    /// It sets colors this Banana does not know.
    Newer,
}

/// The colors of a theme's small picture, each `#rrggbb`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GalleryPreview {
    pub bg: String,
    pub side: String,
    pub bar: String,
    pub card: String,
    pub text: String,
    pub text2: String,
    pub accent: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GalleryTheme {
    pub id: String,
    pub name: String,
    pub author: String,
    pub state: GalleryState,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub preview: Option<GalleryPreview>,
}

/// Why an install or remove did not happen.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum GalleryProblem {
    /// The themes folder holds as many themes as Banana reads.
    Full,
    NotWritten,
}

/// Which install or remove this answers, and what stopped it, if something did.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GalleryAnswer {
    pub id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub problem: Option<GalleryProblem>,
}

/// The `themeGallery` message.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GalleryList {
    pub status: GalleryStatus,
    pub themes: Vec<GalleryTheme>,
    /// Set only in the answer to an install or remove.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub answered: Option<GalleryAnswer>,
}
