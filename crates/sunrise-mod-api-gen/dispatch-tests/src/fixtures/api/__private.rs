pub mod __private {
    #[derive(Clone, Copy)]
    pub struct SelectedBlockScreenEffectRenderer;
    pub use super::ConfigurationTaskRegistration;
    pub fn stack_untouched(
        stack: Option<&super::ItemStack>,
        original: Option<&super::ItemStack>,
    ) -> bool {
        stack == original
    }
    pub trait DebugEntryStates {
        fn is_enabled(&self, id: &str) -> bool;
    }
}
