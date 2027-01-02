//! Startup registration and native values for mod smithing recipe kinds.
use super::crafting_recipes::{RecipeDecoder, RecipeDispatch, registered};
use super::*;

/// What a smithing table holds (`SmithingRecipeInput`): full stacks with their
/// counts and components, `None` for an empty slot. At least one slot is filled.
#[derive(Clone, Debug, Default, PartialEq, sunrise_mod_api_macros::Wire)]
#[non_exhaustive]
pub struct SmithingInput {
    /// The template slot.
    pub template: Option<crate::ItemStack>,
    /// The base slot.
    pub base: Option<crate::ItemStack>,
    /// The addition slot.
    pub addition: Option<crate::ItemStack>,
}
impl SmithingInput {
    /// The three slots of a smithing table, left to right.
    pub fn new(
        template: Option<crate::ItemStack>,
        base: Option<crate::ItemStack>,
        addition: Option<crate::ItemStack>,
    ) -> Self {
        Self {
            template,
            base,
            addition,
        }
    }
}

/// A mod's JSON smithing serializer and pure matching callbacks (a mod's own
/// `SmithingRecipe`).
///
/// Use `register_smithing_recipe_serializer` in `Hooks::register`. Its recipes
/// have the type `minecraft:smithing` and are tried with the vanilla ones, in the
/// registration order of all recipe files; the first match makes the result. The
/// table then works as for a vanilla recipe: a take uses one item of each filled
/// slot, awards the recipe and fires `player_item_smithed`, and three filled slots
/// with no result show the error arrow.
///
/// A smithing slot takes an item some vanilla recipe names there. List the others
/// this kind takes in the `smithing_template`, `smithing_base` and
/// `smithing_addition` sets of [`recipe_property_sets`](crate::Hooks::recipe_property_sets).
///
/// The callbacks run on the server; a client is sent the result. The loader retains
/// each decoded value with its owning serializer for the recipe generation, so the
/// value stays in process and needs no `Wire` implementation.
pub trait SmithingRecipeKind: Send + Sync + 'static {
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
    /// `Recipe.isSpecial`, asked once per decoded value: true hides it from `/recipe` and awards.
    fn is_special(&self, value: &Self::Value) -> bool {
        let _ = value;
        false
    }
    /// `SmithingRecipe.matches`: whether this value makes something of `input`. The context
    /// reads the owning frozen resource generation; unavailable tags should not match.
    fn matches(
        &self,
        context: &dyn crate::LoopContext,
        value: &Self::Value,
        input: &SmithingInput,
    ) -> bool;
    /// `SmithingRecipe.assemble` after a successful match. Counts must be 1 through 99;
    /// `None`, an unknown item key and a larger count leave the result slot empty, and no
    /// later recipe is tried. `context` is an [`ItemIdLookup`](crate::ItemIdLookup), so the
    /// result can carry item NBT without a game host.
    fn assemble(
        &self,
        context: &dyn crate::LoopContext,
        value: &Self::Value,
        input: &SmithingInput,
    ) -> Option<crate::ItemStack>;
}

struct Smithing<K>(K);

impl<K: SmithingRecipeKind> RecipeDecoder for Smithing<K> {
    fn load(self: Arc<Self>, json: &str) -> Result<Arc<dyn RecipeDispatch>, String> {
        let value = self.0.decode(json)?;
        Ok(Arc::new(SmithingRecipe { kind: self, value }))
    }
}

struct SmithingRecipe<K: SmithingRecipeKind> {
    kind: Arc<Smithing<K>>,
    value: K::Value,
}

impl<K: SmithingRecipeKind> RecipeDispatch for SmithingRecipe<K> {
    fn write(&self) -> Result<String, String> {
        self.kind.0.write(&self.value)
    }

    fn is_special(&self) -> bool {
        self.kind.0.is_special(&self.value)
    }

    fn smith(
        &self,
        context: &dyn crate::LoopContext,
        input: &SmithingInput,
    ) -> Option<Option<crate::ItemStack>> {
        let Self { kind, value } = self;
        kind.0
            .matches(context, value, input)
            .then(|| kind.0.assemble(context, value, input))
    }
}

impl dyn Registrar + '_ {
    /// Register a smithing kind once at startup. Bare names use the declaring mod's
    /// namespace; explicit valid `namespace:path` keys keep their namespace. Duplicate
    /// names, built-in serializers and malformed ids refuse startup, naming the kind.
    pub fn register_smithing_recipe_serializer<K: SmithingRecipeKind>(
        &mut self,
        name: &str,
        kind: K,
    ) {
        self.add_recipe_serializer(name, "minecraft:smithing", registered(Smithing(kind)));
    }
}
