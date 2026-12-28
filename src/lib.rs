//! Gestion des tickets d'un hotspot MikroTik.
//!
//! Ordre de lecture conseillé pour découvrir le code :
//! `codes` → `duree` → `routeros` → `hotspot` → `base` → `preferences` → `web`.

pub mod base;
pub mod codes;
pub mod duree;
pub mod hotspot;
pub mod import;
pub mod preferences;
pub mod routeros;
pub mod scripts;
pub mod web;
