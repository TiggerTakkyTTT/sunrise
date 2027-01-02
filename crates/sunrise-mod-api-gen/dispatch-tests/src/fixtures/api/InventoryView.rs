#[derive(Clone, Copy)]
pub struct InventoryView<'a>(pub std::marker::PhantomData<&'a ()>);
