//! Estado compartido de VS Voxi: carpetas, cliente HTTP, proyectos, lotes MCP, componentes y Voxi.
use crate::components::Components;
use crate::paths::Layout;
use crate::projects::Projects;
use crate::voxi::Voxi;
use serde_json::Value;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

pub struct Engine {
    pub layout: Layout,
    pub http: reqwest::Client,
    pub projects: Projects,
    pub jobs: Mutex<HashMap<String, Value>>,
    pub components: Components,
    pub voxi: Voxi,
    pub version: String,
}

impl Engine {
    pub fn new(layout: Layout) -> Arc<Engine> {
        layout.ensure_dirs();
        crate::paths::repair_venv_homes(&layout.engine_root);
        let version = env!("CARGO_PKG_VERSION").to_string();
        let http = reqwest::Client::builder().user_agent(format!("VS-Voxi/{version}")).connect_timeout(std::time::Duration::from_secs(20)).build().expect("cliente HTTP");
        Arc::new(Engine {
            components: Components::new(layout.clone(), &version, http.clone()),
            voxi: Voxi::new(&layout),
            projects: Projects::default(),
            jobs: Mutex::new(HashMap::new()),
            http,
            layout,
            version,
        })
    }
}
