//! The `exp_bottle` hook: declarations the mod API generator reads (see `hooks/mod.rs`).

pub trait Hooks {
    /// A thrown experience bottle broke at `pos` and its experience is about to be awarded
    /// (`ThrownExperienceBottle.onHit`, after the splash and the roll, before
    /// `ExperienceOrb.awardWithDirection`). `stack` is the thrown item, a single one with its
    /// components. `experience` starts as vanilla's roll of 3 to 11 points: change it to award
    /// another amount, or set 0 or less to spawn no orbs. The roll is already drawn, so an
    /// answer never moves the random sequence of the splash. Each mod sees the amount the
    /// mods before it left. Server-side.
    #[hook(
        target = "sunrise_gameplay::game::native_hooks::base::ServerGame<'_>::native_exp_bottle",
        dispatch = "flat",
        side = "server",
        contract = "listen",
        neoforge = "none (NeoForge has no such event)",
        paper = "ExpBottleEvent",
        version = 2
    )]
    fn exp_bottle(pos: [f64; 3], stack: &ItemStack, experience: &mut i32);
}
