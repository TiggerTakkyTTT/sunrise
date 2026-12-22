//! Vanilla 26.4 data-pack loot context and command-consumer validation
//! (`ValidationContext`, `Validatable`, `LootContextParamSets`, `ValidationWrapper`).
//!
//! Distinguishes warnings (`AlwaysFalseWarning`, `AlwaysTrueWarning`, `MinBoundsProblem`)
//! from errors (`ParametersNotProvidedProblem`, `RecursiveElementReferenceProblem`,
//! `RecursiveTagReferenceProblem`):
//! - Warning-only entries still load and pass command validation.
//! - Guarded clauses (`condition` on modifiers, pools, entries, dispatcher cases) skip
//!   validating their body when the condition is statically `false` in the consumer's
//!   [`ContextKeySet`].
//! - Recursive element ID and `#tag` references are always reported as errors.

use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

/// `net.minecraft.world.level.storage.loot.parameters.LootContextParams`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[repr(u8)]
pub enum ContextKey {
    ThisEntity = 0,
    LastDamagePlayer = 1,
    DamageSource = 2,
    AttackingEntity = 3,
    DirectAttackingEntity = 4,
    Origin = 5,
    BlockState = 6,
    BlockEntity = 7,
    Tool = 8,
    ExplosionRadius = 9,
    AdditionalCostComponentAllowed = 10,
    Container = 11,
    InteractingEntity = 12,
    TargetEntity = 13,
    EnchantmentActive = 14,
    EnchantmentLevel = 15,
}

impl ContextKey {
    const fn bit(self) -> u32 {
        1u32 << (self as u8)
    }

    pub const fn id(self) -> &'static str {
        match self {
            Self::ThisEntity => "minecraft:this_entity",
            Self::LastDamagePlayer => "minecraft:last_damage_player",
            Self::DamageSource => "minecraft:damage_source",
            Self::AttackingEntity => "minecraft:attacking_entity",
            Self::DirectAttackingEntity => "minecraft:direct_attacking_entity",
            Self::Origin => "minecraft:origin",
            Self::BlockState => "minecraft:block_state",
            Self::BlockEntity => "minecraft:block_entity",
            Self::Tool => "minecraft:tool",
            Self::ExplosionRadius => "minecraft:explosion_radius",
            Self::AdditionalCostComponentAllowed => "minecraft:additional_cost_component_allowed",
            Self::Container => "minecraft:container",
            Self::InteractingEntity => "minecraft:interacting_entity",
            Self::TargetEntity => "minecraft:target_entity",
            Self::EnchantmentActive => "minecraft:enchantment_active",
            Self::EnchantmentLevel => "minecraft:enchantment_level",
        }
    }

    const ALL: [Self; 16] = [
        Self::ThisEntity,
        Self::LastDamagePlayer,
        Self::DamageSource,
        Self::AttackingEntity,
        Self::DirectAttackingEntity,
        Self::Origin,
        Self::BlockState,
        Self::BlockEntity,
        Self::Tool,
        Self::ExplosionRadius,
        Self::AdditionalCostComponentAllowed,
        Self::Container,
        Self::InteractingEntity,
        Self::TargetEntity,
        Self::EnchantmentActive,
        Self::EnchantmentLevel,
    ];
}

/// Bitset of [`ContextKey`]s.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ContextKeyBits(u32);

impl ContextKeyBits {
    pub const EMPTY: Self = Self(0);
    pub const ALL: Self = Self((1u32 << 16) - 1);

    pub const fn of(keys: &[ContextKey]) -> Self {
        let mut bits = 0u32;
        let mut i = 0;
        while i < keys.len() {
            bits |= keys[i].bit();
            i += 1;
        }
        Self(bits)
    }

    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    pub const fn contains_all(self, required: Self) -> bool {
        (self.0 & required.0) == required.0
    }

    pub const fn difference(self, allowed: Self) -> Self {
        Self(self.0 & !allowed.0)
    }

    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    pub fn keys(self) -> Vec<ContextKey> {
        ContextKey::ALL
            .into_iter()
            .filter(|k| (self.0 & k.bit()) != 0)
            .collect()
    }
}

/// `net.minecraft.util.context.ContextKeySet` / `LootContextParamSets`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ContextKeySet {
    pub name: &'static str,
    pub allowed: ContextKeyBits,
}

impl ContextKeySet {
    pub const EMPTY: Self = Self {
        name: "minecraft:empty",
        allowed: ContextKeyBits::EMPTY,
    };
    pub const ALL_PARAMS: Self = Self {
        name: "minecraft:generic",
        allowed: ContextKeyBits::ALL,
    };
    pub const COMMAND_PREDICATE: Self = Self {
        name: "minecraft:command_predicate",
        allowed: ContextKeyBits::of(&[ContextKey::Origin, ContextKey::ThisEntity]),
    };
    pub const COMMAND_MODIFIER: Self = Self {
        name: "minecraft:command_modifier",
        allowed: ContextKeyBits::of(&[ContextKey::Origin, ContextKey::ThisEntity]),
    };
    pub const COMMAND_SLOT_SOURCE: Self = Self {
        name: "minecraft:command_slot_source",
        allowed: ContextKeyBits::of(&[
            ContextKey::Origin,
            ContextKey::Container,
            ContextKey::ThisEntity,
        ]),
    };
    pub const COMMAND_COMPUTE_DEFAULT: Self = Self {
        name: "minecraft:command_compute_default",
        allowed: ContextKeyBits::of(&[ContextKey::Origin, ContextKey::ThisEntity]),
    };
    pub const COMMAND_COMPUTE_POSITION: Self = Self {
        name: "minecraft:command_compute_position",
        allowed: ContextKeyBits::of(&[
            ContextKey::Origin,
            ContextKey::BlockState,
            ContextKey::ThisEntity,
            ContextKey::BlockEntity,
        ]),
    };
    pub const COMMAND_COMPUTE_ENTITY: Self = Self {
        name: "minecraft:command_compute_entity",
        allowed: ContextKeyBits::of(&[
            ContextKey::Origin,
            ContextKey::TargetEntity,
            ContextKey::ThisEntity,
        ]),
    };
    pub const CHEST: Self = Self {
        name: "minecraft:chest",
        allowed: ContextKeyBits::of(&[ContextKey::Origin, ContextKey::ThisEntity]),
    };
    pub const ENTITY: Self = Self {
        name: "minecraft:entity",
        allowed: ContextKeyBits::of(&[
            ContextKey::ThisEntity,
            ContextKey::Origin,
            ContextKey::DamageSource,
            ContextKey::AttackingEntity,
            ContextKey::DirectAttackingEntity,
            ContextKey::LastDamagePlayer,
        ]),
    };
    pub const BLOCK: Self = Self {
        name: "minecraft:block",
        allowed: ContextKeyBits::of(&[
            ContextKey::BlockState,
            ContextKey::Origin,
            ContextKey::Tool,
            ContextKey::ThisEntity,
            ContextKey::BlockEntity,
            ContextKey::ExplosionRadius,
        ]),
    };
    pub const FISHING: Self = Self {
        name: "minecraft:fishing",
        allowed: ContextKeyBits::of(&[
            ContextKey::Origin,
            ContextKey::Tool,
            ContextKey::ThisEntity,
        ]),
    };

    pub fn from_name(name: &str) -> Option<Self> {
        let normalized = normalize_id(name);
        match normalized.as_str() {
            "minecraft:empty" => Some(Self::EMPTY),
            "minecraft:generic" => Some(Self::ALL_PARAMS),
            "minecraft:command_predicate" => Some(Self::COMMAND_PREDICATE),
            "minecraft:command_modifier" => Some(Self::COMMAND_MODIFIER),
            "minecraft:command_slot_source" => Some(Self::COMMAND_SLOT_SOURCE),
            "minecraft:command_compute_default" => Some(Self::COMMAND_COMPUTE_DEFAULT),
            "minecraft:command_compute_position" => Some(Self::COMMAND_COMPUTE_POSITION),
            "minecraft:command_compute_entity" => Some(Self::COMMAND_COMPUTE_ENTITY),
            "minecraft:chest" => Some(Self::CHEST),
            "minecraft:entity" => Some(Self::ENTITY),
            "minecraft:block" => Some(Self::BLOCK),
            "minecraft:fishing" => Some(Self::FISHING),
            _ => None,
        }
    }
}

/// Severity matching `ProblemReporter.Warning` vs `ProblemReporter.Error`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Severity {
    Warning,
    Error,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ValidationProblem {
    pub severity: Severity,
    pub path: String,
    pub message: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ValidationReport {
    pub problems: Vec<ValidationProblem>,
}

impl ValidationReport {
    pub fn has_errors(&self) -> bool {
        self.problems.iter().any(|p| p.severity == Severity::Error)
    }

    pub fn has_warnings(&self) -> bool {
        self.problems
            .iter()
            .any(|p| p.severity == Severity::Warning)
    }

    pub fn has_any_problems(&self) -> bool {
        !self.problems.is_empty()
    }

    pub fn warnings(&self) -> impl Iterator<Item = &ValidationProblem> {
        self.problems
            .iter()
            .filter(|p| p.severity == Severity::Warning)
    }

    pub fn errors(&self) -> impl Iterator<Item = &ValidationProblem> {
        self.problems
            .iter()
            .filter(|p| p.severity == Severity::Error)
    }

    fn report(&mut self, severity: Severity, path: &str, message: String) {
        self.problems.push(ValidationProblem {
            severity,
            path: path.to_owned(),
            message,
        });
    }
}

/// Lookup surface for named predicates, item modifiers, and their tags.
pub struct LootCatalog<'a> {
    pub predicates: &'a BTreeMap<String, Value>,
    pub item_modifiers: &'a BTreeMap<String, Value>,
    pub predicate_tags: &'a BTreeMap<String, Vec<String>>,
    pub item_modifier_tags: &'a BTreeMap<String, Vec<String>>,
}

static EMPTY_TAGS: std::sync::LazyLock<BTreeMap<String, Vec<String>>> =
    std::sync::LazyLock::new(BTreeMap::new);

impl<'a> LootCatalog<'a> {
    pub fn from_maps(
        predicates: &'a BTreeMap<String, Value>,
        item_modifiers: &'a BTreeMap<String, Value>,
    ) -> Self {
        Self {
            predicates,
            item_modifiers,
            predicate_tags: &EMPTY_TAGS,
            item_modifier_tags: &EMPTY_TAGS,
        }
    }

    pub fn with_tags(
        predicates: &'a BTreeMap<String, Value>,
        item_modifiers: &'a BTreeMap<String, Value>,
        predicate_tags: &'a BTreeMap<String, Vec<String>>,
        item_modifier_tags: &'a BTreeMap<String, Vec<String>>,
    ) -> Self {
        Self {
            predicates,
            item_modifiers,
            predicate_tags,
            item_modifier_tags,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum VisitedRef {
    Element(&'static str, String),
    Tag(&'static str, String),
}

struct Validator<'a> {
    catalog: &'a LootCatalog<'a>,
    context_set: ContextKeySet,
    visited: BTreeSet<VisitedRef>,
    report: ValidationReport,
}

impl<'a> Validator<'a> {
    fn new(catalog: &'a LootCatalog<'a>, context_set: ContextKeySet) -> Self {
        Self {
            catalog,
            context_set,
            visited: BTreeSet::new(),
            report: ValidationReport::default(),
        }
    }

    fn enter_element(&mut self, registry: &'static str, id: &str, path: &str) -> bool {
        let key = VisitedRef::Element(registry, normalize_id(id));
        if self.visited.contains(&key) {
            self.report.report(
                Severity::Error,
                path,
                format!(
                    "{} of type {registry} is recursively called",
                    normalize_id(id)
                ),
            );
            return false;
        }
        self.visited.insert(key);
        true
    }

    fn leave_element(&mut self, registry: &'static str, id: &str) {
        self.visited
            .remove(&VisitedRef::Element(registry, normalize_id(id)));
    }

    fn enter_tag(&mut self, registry: &'static str, tag: &str, path: &str) -> bool {
        let key = VisitedRef::Tag(registry, normalize_id(tag));
        if self.visited.contains(&key) {
            self.report.report(
                Severity::Error,
                path,
                format!(
                    "#{} of type {registry} is recursively called",
                    normalize_id(tag)
                ),
            );
            return false;
        }
        self.visited.insert(key);
        true
    }

    fn leave_tag(&mut self, registry: &'static str, tag: &str) {
        self.visited
            .remove(&VisitedRef::Tag(registry, normalize_id(tag)));
    }

    fn check_required_params(&mut self, required: ContextKeyBits, path: &str) {
        let missing = required.difference(self.context_set.allowed);
        if !missing.is_empty() {
            let names: Vec<&str> = missing.keys().into_iter().map(ContextKey::id).collect();
            self.report.report(
                Severity::Error,
                path,
                format!(
                    "Parameters [{}] are not provided in this context",
                    names.join(", ")
                ),
            );
        }
    }

    fn validate_condition_holder(
        &mut self,
        value: &Value,
        path: &str,
        check_constant: bool,
    ) -> bool {
        self.validate_condition_value(value, path);
        if check_constant {
            let mut const_visited = BTreeSet::new();
            let constant = self.constant_condition_value(value, &mut const_visited);
            if constant == Some(false) {
                self.report.report(
                    Severity::Warning,
                    path,
                    format!(
                        "Condition is always false in context {}",
                        self.context_set.name
                    ),
                );
                return false;
            }
            if constant == Some(true) {
                self.report.report(
                    Severity::Warning,
                    path,
                    format!(
                        "Condition is always true in context {}",
                        self.context_set.name
                    ),
                );
            }
        }
        true
    }

    fn validate_condition_value(&mut self, value: &Value, path: &str) {
        match value {
            Value::String(s) => {
                if let Some(tag) = s.strip_prefix('#') {
                    self.validate_predicate_tag(tag, path);
                } else {
                    self.validate_predicate_id(s, path);
                }
            }
            Value::Array(items) => {
                for (i, item) in items.iter().enumerate() {
                    self.validate_condition_value(item, &format!("{path}[{i}]"));
                }
            }
            Value::Object(obj) => {
                let kind = condition_type(obj);
                match kind.as_deref() {
                    Some("minecraft:reference") => {
                        if let Some(name) = obj.get("name").and_then(Value::as_str) {
                            self.validate_predicate_id(name, &format!("{path}.name"));
                        }
                    }
                    Some("minecraft:inverted") => {
                        if let Some(term) = obj.get("term") {
                            self.validate_condition_value(term, &format!("{path}.term"));
                        }
                    }
                    Some("minecraft:all_of" | "minecraft:any_of") => {
                        if let Some(terms) = obj.get("terms") {
                            self.validate_condition_holder_set(terms, &format!("{path}.terms"));
                        }
                    }
                    _ => {
                        // Other conditions (`ContextUser` etc.) do not report
                        // `ParametersNotProvidedProblem` as an error on `validate`;
                        // their missing params are surfaced via `constantValue` -> `AlwaysFalseWarning`.
                    }
                }
            }
            _ => {}
        }
    }

    fn validate_condition_holder_set(&mut self, value: &Value, path: &str) {
        match value {
            Value::String(s) => {
                if let Some(tag) = s.strip_prefix('#') {
                    self.validate_predicate_tag(tag, path);
                } else {
                    self.validate_predicate_id(s, path);
                }
            }
            Value::Array(items) => {
                for (i, item) in items.iter().enumerate() {
                    self.validate_condition_value(item, &format!("{path}[{i}]"));
                }
            }
            Value::Object(_) => self.validate_condition_value(value, path),
            _ => {}
        }
    }

    fn validate_predicate_id(&mut self, raw_id: &str, path: &str) {
        let id = normalize_id(raw_id);
        if !self.enter_element("minecraft:predicate", &id, path) {
            return;
        }
        if let Some(target) = self.catalog.predicates.get(&id) {
            self.validate_condition_value(target, path);
        }
        self.leave_element("minecraft:predicate", &id);
    }

    fn validate_predicate_tag(&mut self, raw_tag: &str, path: &str) {
        let tag = normalize_id(raw_tag);
        if !self.enter_tag("minecraft:predicate", &tag, path) {
            return;
        }
        if let Some(entries) = self.catalog.predicate_tags.get(&tag) {
            for (i, entry) in entries.iter().enumerate() {
                if let Some(nested_tag) = entry.strip_prefix('#') {
                    self.validate_predicate_tag(nested_tag, &format!("{path}[{i}]"));
                } else {
                    self.validate_predicate_id(entry, &format!("{path}[{i}]"));
                }
            }
        }
        self.leave_tag("minecraft:predicate", &tag);
    }

    /// `LootItemCondition.constantValue(ConstantConditionEvaluationContext)`.
    fn constant_condition_value(
        &self,
        value: &Value,
        visited: &mut BTreeSet<VisitedRef>,
    ) -> Option<bool> {
        match value {
            Value::String(s) => {
                if let Some(tag) = s.strip_prefix('#') {
                    let tag_id = normalize_id(tag);
                    let key = VisitedRef::Tag("minecraft:predicate", tag_id.clone());
                    if !visited.insert(key.clone()) {
                        return None;
                    }
                    let entries = self.catalog.predicate_tags.get(&tag_id);
                    let res = entries.and_then(|list| self.constant_all_of_refs(list, visited));
                    visited.remove(&key);
                    res
                } else {
                    self.constant_predicate_id(s, visited)
                }
            }
            Value::Array(items) => self.constant_all_of_values(items, visited),
            Value::Object(obj) => {
                let kind = condition_type(obj)?;
                match kind.as_str() {
                    "minecraft:reference" => {
                        let name = obj.get("name").and_then(Value::as_str)?;
                        self.constant_predicate_id(name, visited)
                    }
                    "minecraft:inverted" => {
                        let term = obj.get("term")?;
                        self.constant_condition_value(term, visited).map(|b| !b)
                    }
                    "minecraft:all_of" => {
                        let terms = obj.get("terms")?;
                        match terms {
                            Value::Array(items) => self.constant_all_of_values(items, visited),
                            Value::String(s) => {
                                if let Some(tag) = s.strip_prefix('#') {
                                    self.constant_condition_value(
                                        &Value::String(format!("#{tag}")),
                                        visited,
                                    )
                                } else {
                                    self.constant_predicate_id(s, visited)
                                }
                            }
                            other => self.constant_condition_value(other, visited),
                        }
                    }
                    "minecraft:any_of" => {
                        let terms = obj.get("terms")?;
                        match terms {
                            Value::Array(items) => self.constant_any_of_values(items, visited),
                            Value::String(s) => {
                                if let Some(tag) = s.strip_prefix('#') {
                                    let tag_id = normalize_id(tag);
                                    let key =
                                        VisitedRef::Tag("minecraft:predicate", tag_id.clone());
                                    if !visited.insert(key.clone()) {
                                        return None;
                                    }
                                    let res =
                                        self.catalog.predicate_tags.get(&tag_id).and_then(|list| {
                                            self.constant_any_of_refs(list, visited)
                                        });
                                    visited.remove(&key);
                                    res
                                } else {
                                    self.constant_predicate_id(s, visited)
                                }
                            }
                            other => self.constant_condition_value(other, visited),
                        }
                    }
                    _ => {
                        let required = condition_required_params(&kind, obj);
                        if !self.context_set.allowed.contains_all(required) {
                            Some(false)
                        } else {
                            None
                        }
                    }
                }
            }
            _ => None,
        }
    }

    fn constant_predicate_id(
        &self,
        raw_id: &str,
        visited: &mut BTreeSet<VisitedRef>,
    ) -> Option<bool> {
        let id = normalize_id(raw_id);
        let key = VisitedRef::Element("minecraft:predicate", id.clone());
        if !visited.insert(key.clone()) {
            return None;
        }
        let res = self
            .catalog
            .predicates
            .get(&id)
            .and_then(|v| self.constant_condition_value(v, visited));
        visited.remove(&key);
        res
    }

    fn constant_all_of_values(
        &self,
        items: &[Value],
        visited: &mut BTreeSet<VisitedRef>,
    ) -> Option<bool> {
        let mut all_true = true;
        for item in items {
            match self.constant_condition_value(item, visited) {
                Some(false) => return Some(false),
                Some(true) => {}
                None => all_true = false,
            }
        }
        if all_true { Some(true) } else { None }
    }

    fn constant_any_of_values(
        &self,
        items: &[Value],
        visited: &mut BTreeSet<VisitedRef>,
    ) -> Option<bool> {
        let mut all_false = true;
        for item in items {
            match self.constant_condition_value(item, visited) {
                Some(true) => return Some(true),
                Some(false) => {}
                None => all_false = false,
            }
        }
        if all_false { Some(false) } else { None }
    }

    fn constant_all_of_refs(
        &self,
        refs: &[String],
        visited: &mut BTreeSet<VisitedRef>,
    ) -> Option<bool> {
        let mut all_true = true;
        for entry in refs {
            let val = Value::String(entry.clone());
            match self.constant_condition_value(&val, visited) {
                Some(false) => return Some(false),
                Some(true) => {}
                None => all_true = false,
            }
        }
        if all_true { Some(true) } else { None }
    }

    fn constant_any_of_refs(
        &self,
        refs: &[String],
        visited: &mut BTreeSet<VisitedRef>,
    ) -> Option<bool> {
        let mut all_false = true;
        for entry in refs {
            let val = Value::String(entry.clone());
            match self.constant_condition_value(&val, visited) {
                Some(true) => return Some(true),
                Some(false) => {}
                None => all_false = false,
            }
        }
        if all_false { Some(false) } else { None }
    }

    fn validate_modifier_value(&mut self, value: &Value, path: &str) {
        match value {
            Value::String(s) => {
                if let Some(tag) = s.strip_prefix('#') {
                    self.validate_modifier_tag(tag, path);
                } else {
                    self.validate_modifier_id(s, path);
                }
            }
            Value::Array(items) => {
                for (i, item) in items.iter().enumerate() {
                    self.validate_modifier_value(item, &format!("{path}[{i}]"));
                }
            }
            Value::Object(obj) => {
                // Guarded clause check (`LootItemConditionalFunction.validate`).
                let can_pass = if let Some(cond) = obj.get("condition") {
                    self.validate_condition_holder(cond, &format!("{path}.condition"), true)
                } else if let Some(conds) = obj.get("conditions") {
                    self.validate_condition_holder(conds, &format!("{path}.conditions"), true)
                } else {
                    true
                };
                if !can_pass {
                    return;
                }
                let Some(kind) = modifier_type(obj) else {
                    return;
                };
                match kind.as_str() {
                    "minecraft:reference" => {
                        if let Some(name) = obj.get("name").and_then(Value::as_str) {
                            self.validate_modifier_id(name, &format!("{path}.name"));
                        }
                    }
                    "minecraft:sequence" => {
                        if let Some(functions) = obj.get("functions") {
                            self.validate_modifier_holder_set(
                                functions,
                                &format!("{path}.functions"),
                            );
                        }
                    }
                    "minecraft:filtered" => {
                        if let Some(on_pass) = obj.get("on_pass") {
                            self.validate_modifier_value(on_pass, &format!("{path}.on_pass"));
                        }
                        if let Some(on_fail) = obj.get("on_fail") {
                            self.validate_modifier_value(on_fail, &format!("{path}.on_fail"));
                        }
                        if let Some(modifier) = obj.get("modifier") {
                            self.validate_modifier_value(modifier, &format!("{path}.modifier"));
                        }
                    }
                    "minecraft:modify_contents" => {
                        if let Some(modifier) = obj.get("modifier") {
                            self.validate_modifier_value(modifier, &format!("{path}.modifier"));
                        }
                    }
                    _ => {
                        let required = modifier_required_params(&kind, obj);
                        self.check_required_params(required, path);
                    }
                }
            }
            _ => {}
        }
    }

    fn validate_modifier_holder_set(&mut self, value: &Value, path: &str) {
        match value {
            Value::String(s) => {
                if let Some(tag) = s.strip_prefix('#') {
                    self.validate_modifier_tag(tag, path);
                } else {
                    self.validate_modifier_id(s, path);
                }
            }
            Value::Array(items) => {
                for (i, item) in items.iter().enumerate() {
                    self.validate_modifier_value(item, &format!("{path}[{i}]"));
                }
            }
            Value::Object(_) => self.validate_modifier_value(value, path),
            _ => {}
        }
    }

    fn validate_modifier_id(&mut self, raw_id: &str, path: &str) {
        let id = normalize_id(raw_id);
        if !self.enter_element("minecraft:item_modifier", &id, path) {
            return;
        }
        if let Some(target) = self.catalog.item_modifiers.get(&id) {
            self.validate_modifier_value(target, path);
        }
        self.leave_element("minecraft:item_modifier", &id);
    }

    fn validate_modifier_tag(&mut self, raw_tag: &str, path: &str) {
        let tag = normalize_id(raw_tag);
        if !self.enter_tag("minecraft:item_modifier", &tag, path) {
            return;
        }
        if let Some(entries) = self.catalog.item_modifier_tags.get(&tag) {
            for (i, entry) in entries.iter().enumerate() {
                if let Some(nested_tag) = entry.strip_prefix('#') {
                    self.validate_modifier_tag(nested_tag, &format!("{path}[{i}]"));
                } else {
                    self.validate_modifier_id(entry, &format!("{path}[{i}]"));
                }
            }
        }
        self.leave_tag("minecraft:item_modifier", &tag);
    }
}

fn normalize_id(id: &str) -> String {
    if id.contains(':') {
        id.to_owned()
    } else {
        format!("minecraft:{id}")
    }
}

fn condition_type(obj: &serde_json::Map<String, Value>) -> Option<String> {
    obj.get("type")
        .or_else(|| obj.get("condition"))
        .and_then(Value::as_str)
        .map(normalize_id)
}

fn modifier_type(obj: &serde_json::Map<String, Value>) -> Option<String> {
    obj.get("function")
        .or_else(|| obj.get("type"))
        .and_then(Value::as_str)
        .map(normalize_id)
}

fn entity_target_key(target: &str) -> Option<ContextKey> {
    match target {
        "this" => Some(ContextKey::ThisEntity),
        "attacker" => Some(ContextKey::AttackingEntity),
        "direct_attacker" => Some(ContextKey::DirectAttackingEntity),
        "attacking_player" => Some(ContextKey::LastDamagePlayer),
        "interacting_entity" => Some(ContextKey::InteractingEntity),
        "target_entity" => Some(ContextKey::TargetEntity),
        _ => None,
    }
}

fn block_entity_or_entity_source_key(source: &str) -> Option<ContextKey> {
    match source {
        "block_entity" => Some(ContextKey::BlockEntity),
        other => entity_target_key(other),
    }
}

/// Required context keys for `LootItemCondition.ContextUser` implementations in 26.4.
fn condition_required_params(kind: &str, obj: &serde_json::Map<String, Value>) -> ContextKeyBits {
    match kind {
        "minecraft:match_tool" => ContextKeyBits::of(&[ContextKey::Tool]),
        "minecraft:match_block" | "minecraft:block_state_property" => {
            ContextKeyBits::of(&[ContextKey::BlockState])
        }
        "minecraft:damage_source_properties" => {
            ContextKeyBits::of(&[ContextKey::Origin, ContextKey::DamageSource])
        }
        "minecraft:killed_by_player" => ContextKeyBits::of(&[ContextKey::LastDamagePlayer]),
        "minecraft:survives_explosion" => ContextKeyBits::of(&[ContextKey::ExplosionRadius]),
        "minecraft:enchantment_active_check" => {
            ContextKeyBits::of(&[ContextKey::EnchantmentActive])
        }
        "minecraft:location_check" | "minecraft:environment_attribute_check" => {
            ContextKeyBits::of(&[ContextKey::Origin])
        }
        "minecraft:entity_properties" | "minecraft:entity_scores" => obj
            .get("entity")
            .and_then(Value::as_str)
            .and_then(entity_target_key)
            .map_or(ContextKeyBits::EMPTY, |k| ContextKeyBits::of(&[k])),
        "minecraft:table_bonus" => ContextKeyBits::of(&[ContextKey::Tool]),
        "minecraft:random_chance_with_enchanted_bonus" => {
            ContextKeyBits::of(&[ContextKey::AttackingEntity])
        }
        _ => ContextKeyBits::EMPTY,
    }
}

/// Required context keys for `LootItemFunction` implementations in 26.4.
fn modifier_required_params(kind: &str, obj: &serde_json::Map<String, Value>) -> ContextKeyBits {
    let mut required = match kind {
        "minecraft:copy_state" => ContextKeyBits::of(&[ContextKey::BlockState]),
        "minecraft:copy_name" | "minecraft:copy_components" => obj
            .get("source")
            .and_then(Value::as_str)
            .and_then(block_entity_or_entity_source_key)
            .map_or(ContextKeyBits::EMPTY, |k| ContextKeyBits::of(&[k])),
        "minecraft:copy_custom_data" => match obj.get("source") {
            Some(Value::String(s)) => block_entity_or_entity_source_key(s)
                .map_or(ContextKeyBits::EMPTY, |k| ContextKeyBits::of(&[k])),
            Some(Value::Object(src)) => {
                if src
                    .get("type")
                    .and_then(Value::as_str)
                    .map(normalize_id)
                    .as_deref()
                    == Some("minecraft:context")
                {
                    src.get("target")
                        .and_then(Value::as_str)
                        .and_then(block_entity_or_entity_source_key)
                        .map_or(ContextKeyBits::EMPTY, |k| ContextKeyBits::of(&[k]))
                } else {
                    ContextKeyBits::EMPTY
                }
            }
            _ => ContextKeyBits::EMPTY,
        },
        "minecraft:enchanted_count_increase" => ContextKeyBits::of(&[ContextKey::AttackingEntity]),
        "minecraft:exploration_map" => ContextKeyBits::of(&[ContextKey::Origin]),
        "minecraft:set_name" | "minecraft:set_lore" => obj
            .get("target")
            .or_else(|| obj.get("entity"))
            .and_then(Value::as_str)
            .and_then(entity_target_key)
            .map_or(ContextKeyBits::EMPTY, |k| ContextKeyBits::of(&[k])),
        "minecraft:explosion_decay" => ContextKeyBits::of(&[ContextKey::ExplosionRadius]),
        "minecraft:apply_bonus" => ContextKeyBits::of(&[ContextKey::Tool]),
        _ => ContextKeyBits::EMPTY,
    };

    // Nested number providers (e.g. `set_count.count`, `set_damage.damage`, `limit_count.limit`).
    for field in ["count", "damage", "limit", "levels", "amount"] {
        if let Some(sub) = obj.get(field) {
            required = required.union(number_provider_required_params(sub));
        }
    }
    required
}

fn number_provider_required_params(value: &Value) -> ContextKeyBits {
    let Value::Object(obj) = value else {
        return ContextKeyBits::EMPTY;
    };
    let kind = obj.get("type").and_then(Value::as_str).map(normalize_id);
    match kind.as_deref() {
        Some("minecraft:enchantment_level") => ContextKeyBits::of(&[ContextKey::EnchantmentLevel]),
        Some("minecraft:score") => match obj.get("target") {
            Some(Value::String(s)) => {
                entity_target_key(s).map_or(ContextKeyBits::EMPTY, |k| ContextKeyBits::of(&[k]))
            }
            Some(Value::Object(t)) => {
                if t.get("type")
                    .and_then(Value::as_str)
                    .map(normalize_id)
                    .as_deref()
                    == Some("minecraft:context")
                {
                    t.get("target")
                        .and_then(Value::as_str)
                        .and_then(entity_target_key)
                        .map_or(ContextKeyBits::EMPTY, |k| ContextKeyBits::of(&[k]))
                } else {
                    ContextKeyBits::EMPTY
                }
            }
            _ => ContextKeyBits::EMPTY,
        },
        _ => ContextKeyBits::EMPTY,
    }
}

/// Validates a predicate (inline or named) in the given [`ContextKeySet`].
pub fn validate_predicate(
    catalog: &LootCatalog<'_>,
    root_id: Option<&str>,
    value: &Value,
    context_set: ContextKeySet,
) -> ValidationReport {
    let mut v = Validator::new(catalog, context_set);
    let path = root_id.unwrap_or("<inline>");
    if let Some(id) = root_id {
        if v.enter_element("minecraft:predicate", id, path) {
            v.validate_condition_holder(value, path, true);
            v.leave_element("minecraft:predicate", id);
        }
    } else {
        v.validate_condition_holder(value, path, true);
    }
    v.report
}

/// Validates an item modifier (inline or named) in the given [`ContextKeySet`].
pub fn validate_item_modifier(
    catalog: &LootCatalog<'_>,
    root_id: Option<&str>,
    value: &Value,
    context_set: ContextKeySet,
) -> ValidationReport {
    let mut v = Validator::new(catalog, context_set);
    let path = root_id.unwrap_or("<inline>");
    if let Some(id) = root_id {
        if v.enter_element("minecraft:item_modifier", id, path) {
            v.validate_modifier_value(value, path);
            v.leave_element("minecraft:item_modifier", id);
        }
    } else {
        v.validate_modifier_value(value, path);
    }
    v.report
}

/// Validates all named predicates and item modifiers in a pack catalog under `ALL_PARAMS`,
/// returning per-entry reports. Warning-only entries are kept; entries with errors are
/// reported in `invalid_predicates` / `invalid_modifiers`.
#[derive(Clone, Debug, Default)]
pub struct PackValidationSummary {
    pub warnings: Vec<(String, String)>,
    pub invalid_predicates: BTreeMap<String, Vec<String>>,
    pub invalid_modifiers: BTreeMap<String, Vec<String>>,
}

pub fn validate_pack_catalog(catalog: &LootCatalog<'_>) -> PackValidationSummary {
    let mut summary = PackValidationSummary::default();

    let mut pred_ids: Vec<&String> = catalog.predicates.keys().collect();
    pred_ids.sort();
    for id in pred_ids {
        let value = &catalog.predicates[id];
        let report = validate_predicate(catalog, Some(id), value, ContextKeySet::ALL_PARAMS);
        for w in report.warnings() {
            summary
                .warnings
                .push((id.clone(), format!("{}: {}", w.path, w.message)));
        }
        if report.has_errors() {
            summary.invalid_predicates.insert(
                id.clone(),
                report
                    .errors()
                    .map(|e| format!("{}: {}", e.path, e.message))
                    .collect(),
            );
        }
    }

    let mut mod_ids: Vec<&String> = catalog.item_modifiers.keys().collect();
    mod_ids.sort();
    for id in mod_ids {
        let value = &catalog.item_modifiers[id];
        let report = validate_item_modifier(catalog, Some(id), value, ContextKeySet::ALL_PARAMS);
        for w in report.warnings() {
            summary
                .warnings
                .push((id.clone(), format!("{}: {}", w.path, w.message)));
        }
        if report.has_errors() {
            summary.invalid_modifiers.insert(
                id.clone(),
                report
                    .errors()
                    .map(|e| format!("{}: {}", e.path, e.message))
                    .collect(),
            );
        }
    }

    summary
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn command_predicate_vs_command_modifier_contexts() {
        let predicates = BTreeMap::new();
        let modifiers = BTreeMap::new();
        let catalog = LootCatalog::from_maps(&predicates, &modifiers);

        // `match_tool` in `command_predicate` is warning-only (AlwaysFalseWarning), NOT an error.
        let match_tool = json!({"type": "minecraft:match_tool"});
        let pred_report = validate_predicate(
            &catalog,
            None,
            &match_tool,
            ContextKeySet::COMMAND_PREDICATE,
        );
        assert!(!pred_report.has_errors(), "{pred_report:?}");
        assert!(pred_report.has_warnings(), "{pred_report:?}");

        // Unguarded `copy_state` in `command_modifier` requires `block_state` -> ERROR.
        let copy_state = json!({
            "function": "minecraft:copy_state",
            "block": "minecraft:oak_log",
            "properties": ["axis"]
        });
        let mod_report =
            validate_item_modifier(&catalog, None, &copy_state, ContextKeySet::COMMAND_MODIFIER);
        assert!(mod_report.has_errors(), "{mod_report:?}");

        // Same `copy_state` in `block` context succeeds with no errors.
        let block_report =
            validate_item_modifier(&catalog, None, &copy_state, ContextKeySet::BLOCK);
        assert!(!block_report.has_errors(), "{block_report:?}");
    }

    #[test]
    fn guarded_clause_skips_body_when_condition_always_false() {
        let predicates = BTreeMap::new();
        let modifiers = BTreeMap::new();
        let catalog = LootCatalog::from_maps(&predicates, &modifiers);

        // Guarded by `match_block` (always false in `command_modifier`) -> warning only, NO error!
        let guarded = json!({
            "function": "minecraft:copy_state",
            "block": "minecraft:oak_log",
            "properties": ["axis"],
            "condition": {"type": "minecraft:match_block"}
        });
        let report =
            validate_item_modifier(&catalog, None, &guarded, ContextKeySet::COMMAND_MODIFIER);
        assert!(
            !report.has_errors(),
            "guarded clause should not error: {report:?}"
        );
        assert!(
            report.has_warnings(),
            "guarded clause should emit AlwaysFalseWarning: {report:?}"
        );

        // Inverted guard (`!match_block` -> AlwaysTrue) DOES validate body -> ERROR!
        let inverted_guard = json!({
            "function": "minecraft:copy_state",
            "block": "minecraft:oak_log",
            "properties": ["axis"],
            "condition": {
                "type": "minecraft:inverted",
                "term": {"type": "minecraft:match_block"}
            }
        });
        let report = validate_item_modifier(
            &catalog,
            None,
            &inverted_guard,
            ContextKeySet::COMMAND_MODIFIER,
        );
        assert!(
            report.has_errors(),
            "inverted guard can pass so body must error: {report:?}"
        );
        assert!(
            report.has_warnings(),
            "inverted guard should emit AlwaysTrueWarning: {report:?}"
        );
    }

    #[test]
    fn detects_recursive_id_and_tag_calls() {
        let mut predicates = BTreeMap::new();
        predicates.insert(
            "test:a".into(),
            json!({"type": "minecraft:reference", "name": "test:b"}),
        );
        predicates.insert(
            "test:b".into(),
            json!({"type": "minecraft:reference", "name": "test:a"}),
        );
        predicates.insert(
            "test:tag_loop".into(),
            json!({"type": "minecraft:all_of", "terms": "#test:loop"}),
        );
        let mut predicate_tags = BTreeMap::new();
        predicate_tags.insert("test:loop".into(), vec!["test:tag_loop".into()]);

        let modifiers = BTreeMap::new();
        let modifier_tags = BTreeMap::new();
        let catalog =
            LootCatalog::with_tags(&predicates, &modifiers, &predicate_tags, &modifier_tags);

        let id_cycle = validate_predicate(
            &catalog,
            Some("test:a"),
            &predicates["test:a"],
            ContextKeySet::ALL_PARAMS,
        );
        assert!(id_cycle.has_errors());
        assert!(
            id_cycle
                .errors()
                .any(|e| e.message.contains("recursively called")),
            "{id_cycle:?}"
        );

        let tag_cycle = validate_predicate(
            &catalog,
            Some("test:tag_loop"),
            &predicates["test:tag_loop"],
            ContextKeySet::ALL_PARAMS,
        );
        assert!(tag_cycle.has_errors());
        assert!(
            tag_cycle
                .errors()
                .any(|e| e.message.contains("recursively called")),
            "{tag_cycle:?}"
        );
    }

    #[test]
    fn pack_catalog_keeps_warning_only_entries_and_rejects_cyclic_ones() {
        let mut predicates = BTreeMap::new();
        predicates.insert(
            "test:always_true".into(),
            json!({"type": "minecraft:all_of", "terms": []}),
        );
        predicates.insert(
            "test:self_cycle".into(),
            json!({"type": "minecraft:reference", "name": "test:self_cycle"}),
        );
        let modifiers = BTreeMap::new();
        let catalog = LootCatalog::from_maps(&predicates, &modifiers);

        let summary = validate_pack_catalog(&catalog);
        assert!(!summary.invalid_predicates.contains_key("test:always_true"));
        assert!(summary.invalid_predicates.contains_key("test:self_cycle"));
        assert!(
            summary
                .warnings
                .iter()
                .any(|(id, _)| id == "test:always_true")
        );
    }

    #[test]
    fn unknown_predicate_tag_does_not_skip_guarded_modifier_validation() {
        let predicates = BTreeMap::new();
        let modifiers = BTreeMap::new();
        let catalog = LootCatalog::from_maps(&predicates, &modifiers);

        // An unloaded/unknown `#test:missing` tag in `any_of` must not evaluate to constant false
        // and silently skip validating the modifier's missing `block_state` parameter.
        let modifier = json!({
            "function": "minecraft:copy_state",
            "block": "minecraft:oak_log",
            "properties": ["axis"],
            "conditions": [
                {"condition": "minecraft:any_of", "terms": "#test:missing"}
            ]
        });
        let report =
            validate_item_modifier(&catalog, None, &modifier, ContextKeySet::COMMAND_MODIFIER);
        assert!(
            report.has_errors(),
            "unknown predicate tag must not hide modifier parameter errors: {report:?}"
        );
    }
}
