//! Startup registration and native values for mod brewing recipe kinds.
use super::crafting_recipes::{RecipeDecoder, RecipeDispatch, registered};
use super::*;

/// One bottle of a brewing stand and its reagent (`BrewingInput`): full stacks with
/// their counts and components.
#[derive(Clone, Debug, PartialEq, sunrise_mod_api_macros::Wire)]
#[non_exhaustive]
pub struct BrewingInput {
    /// The stack in the bottle slot.
    pub input: crate::ItemStack,
    /// The stack in the ingredient slot, before the brew uses one.
    pub reagent: crate::ItemStack,
}
impl BrewingInput {
    /// The stack in one bottle slot and the ingredient above it.
    pub fn new(input: crate::ItemStack, reagent: crate::ItemStack) -> Self {
        Self { input, reagent }
    }
}

/// A mod's JSON brewing serializer and pure matching callbacks (a mod's own
/// `BrewingRecipe`).
///
/// Use `register_brewing_recipe_serializer` in `Hooks::register`. Its recipes have the
/// type `minecraft:brewing` and are tried with the vanilla ones, in the registration order
/// of all recipe files; the first match brews the bottle, and an empty bottle slot is never
/// asked. The stand then works as for a vanilla recipe: a match for any bottle
/// starts the brew, which uses one fuel use, takes 400 ticks at the fuel's normal speed,
/// stops when no bottle matches any more, replaces every matching bottle at once and uses
/// one reagent, whose own remainder stays or drops (`crafting_remainder`).
/// `potion_brew_pre` and `potion_brew_post` fire around it.
///
/// A slot takes an item some vanilla recipe names there. List the others this kind takes
/// in the `brewing_input` and `brewing_reagent` sets of
/// [`recipe_property_sets`](crate::Hooks::recipe_property_sets); a reagent outside its set
/// never brews.
///
/// The callbacks run on the server. The stand asks `matches` every tick while it holds a
/// reagent and a bottle no vanilla recipe brews, so it must be cheap. Like a
/// `BrewingRecipe`, a brewing kind's recipes are special: unknown to `/recipe` and never
/// awarded. The value stays in process and needs no `Wire` implementation.
pub trait BrewingRecipeKind: Send + Sync + 'static {
    /// Mod-owned recipe data decoded once per generation and borrowed by callbacks.
    type Value: Send + Sync + 'static;
    /// Decode a recipe JSON object with its `type` field removed.
    /// Return an error to skip a malformed recipe without refusing other files.
    fn decode(&self, json: &str) -> Result<Self::Value, String>;
    /// Write an equivalent JSON object for Sunrise client synchronization.
    /// The game supplies the registered serializer ID as `type` and applies the packet limits.
    /// Return `Err` to omit this recipe without disabling the writer. A panic disables this
    /// serializer's writer for the session and reports the mod by name.
    fn write(&self, value: &Self::Value) -> Result<String, String>;
    /// `BrewingRecipe.matches`: whether this value brews `input`. The context reads the
    /// owning frozen resource generation; unavailable tags should not match.
    fn matches(
        &self,
        context: &dyn crate::LoopContext,
        value: &Self::Value,
        input: &BrewingInput,
    ) -> bool;
    /// `BrewingRecipe.assemble`: what the bottle slot holds after the brew, once `matches`
    /// answered true for the same stacks. `None` empties the slot. Counts must be 1 through
    /// 99: an unknown item key or a larger count keeps the bottle as it was. `context` is an
    /// [`ItemIdLookup`](crate::ItemIdLookup), so the result can carry item NBT without a game
    /// host.
    fn assemble(
        &self,
        context: &dyn crate::LoopContext,
        value: &Self::Value,
        input: &BrewingInput,
    ) -> Option<crate::ItemStack>;
}

struct Brewing<K>(K);

impl<K: BrewingRecipeKind> RecipeDecoder for Brewing<K> {
    fn load(self: Arc<Self>, json: &str) -> Result<Arc<dyn RecipeDispatch>, String> {
        let value = self.0.decode(json)?;
        Ok(Arc::new(BrewingRecipe { kind: self, value }))
    }
}

struct BrewingRecipe<K: BrewingRecipeKind> {
    kind: Arc<Brewing<K>>,
    value: K::Value,
}

impl<K: BrewingRecipeKind> RecipeDispatch for BrewingRecipe<K> {
    fn write(&self) -> Result<String, String> {
        self.kind.0.write(&self.value)
    }

    /// `BrewingRecipe.isSpecial`.
    fn is_special(&self) -> bool {
        true
    }

    fn brews(&self, context: &dyn crate::LoopContext, input: &BrewingInput) -> bool {
        self.kind.0.matches(context, &self.value, input)
    }

    fn brew(
        &self,
        context: &dyn crate::LoopContext,
        input: &BrewingInput,
    ) -> Option<crate::ItemStack> {
        self.kind.0.assemble(context, &self.value, input)
    }
}

impl dyn Registrar + '_ {
    /// Register a brewing kind once at startup. Bare names use the declaring mod's
    /// namespace; explicit valid `namespace:path` keys keep their namespace. Duplicate
    /// names, built-in serializers and malformed ids refuse startup, naming the kind.
    pub fn register_brewing_recipe_serializer<K: BrewingRecipeKind>(
        &mut self,
        name: &str,
        kind: K,
    ) {
        self.add_recipe_serializer(name, "minecraft:brewing", registered(Brewing(kind)));
    }
}
