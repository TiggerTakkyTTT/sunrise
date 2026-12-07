pub use entity::goals::{Goal, GoalContext, GoalFlags, GoalRegistrar, RegistrarMob, VanillaGoal};
// hidden: the game's goal plumbing, not part of the mod surface
#[doc(hidden)]
pub use entity::goals::{GoalCxBackend, GoalRegistrarBackend};
