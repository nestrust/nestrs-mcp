use crate::McpServer;
use nest_core::{
    injector::instance_wrapper::InjectionToken,
    interfaces::module_definition_interface::{ModuleDefinition, ModuleMetadata, NativeProvider},
};
use rmcp::ServerHandler;
use std::sync::Arc;

#[derive(Default)]
pub struct McpModule;

impl McpModule {
    pub fn for_root<T: ServerHandler + Clone>(handler: T) -> ModuleDefinition {
        let mut module = ModuleMetadata::new::<Self>("McpModule");
        let token = InjectionToken::of::<McpServer<T>>();
        module.providers.push(NativeProvider::value(
            token.clone(),
            "McpServer",
            Arc::new(McpServer::new(handler)),
        ));
        module.exports.push(token);
        ModuleDefinition::dynamic_module(module)
    }
}
