//! Reads pictures straight from the player's own Rob Run install, so the app ships none of
//! the game's art. `unityfs` and `serialized` understand Unity's file formats in general;
//! `icons` knows which of Rob Run's files hold the item table and the icon sheet.

pub mod icons;
pub mod locate;
pub mod serialized;
pub mod unityfs;
