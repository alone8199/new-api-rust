//! HTTP handler 集合。按领域拆分，`routes` 只负责把它们挂到路径上。

pub mod admin;
pub mod compat;
pub mod auth;
pub mod relay;
pub mod oauth;
pub mod ops;
pub mod plugin;
pub mod resource;
pub mod settings;
pub mod system;
