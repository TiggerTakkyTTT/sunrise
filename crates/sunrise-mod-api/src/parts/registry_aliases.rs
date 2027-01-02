//! Early validation for registry alias declarations; startup checks them against the finished registries.
use super::*;
use mod_vocab::__private::{AliasRegistry, RegistryAlias};

impl RegistryAliasesRegistrar for PartRegistrar {
    fn block_alias(&mut self, from: &str, to: &str) -> Result<(), crate::DeclarationError> {
        self.registry_alias(AliasRegistry::Block, from, to)
    }

    fn item_alias(&mut self, from: &str, to: &str) -> Result<(), crate::DeclarationError> {
        self.registry_alias(AliasRegistry::Item, from, to)
    }

    fn block_entity_type_alias(
        &mut self,
        from: &str,
        to: &str,
    ) -> Result<(), crate::DeclarationError> {
        self.registry_alias(AliasRegistry::BlockEntityType, from, to)
    }
}

impl PartRegistrar {
    fn registry_alias(
        &mut self,
        registry: AliasRegistry,
        from: &str,
        to: &str,
    ) -> Result<(), crate::DeclarationError> {
        use crate::DeclarationError;
        let from = qualified(self.mod_id, from);
        let to = qualified(self.mod_id, to);
        let result = (|| {
            if mod_vocab::__private::parts_installation::parts_installed()
                && !REGISTERING_KEYS.with_borrow(Option::is_some)
            {
                return Err(DeclarationError::RegistrationClosed { id: from });
            }
            for id in [&from, &to] {
                if crate::Identifier::parse_namespaced(id).is_none() {
                    return Err(DeclarationError::InvalidId { id: id.clone() });
                }
            }
            let previous = self
                .registry_aliases
                .iter()
                .find(|alias| alias.registry == registry && alias.from == from)
                .map(|alias| &alias.to);
            if previous == Some(&to) {
                return Ok(());
            }
            let reason = if from == to {
                Some("an alias cannot name itself".to_owned())
            } else if let Some(previous) = previous {
                Some(format!("already an alias of {previous:?}"))
            } else if self.has_builtin_entry(registry.id(), &from) {
                Some(format!("already a built-in {} entry", registry.id()))
            } else {
                None
            };
            if let Some(reason) = reason {
                return Err(DeclarationError::Rejected { id: from, reason });
            }
            self.registry_aliases.push(RegistryAlias {
                mod_id: self.mod_id,
                registry,
                from,
                to,
            });
            Ok(())
        })();
        result.inspect_err(|error| {
            self.refused.push(format!(
                "mod {} {} alias declaration refused: {error}",
                self.mod_id,
                registry.id()
            ));
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::DeclarationError;

    #[test]
    fn aliases_qualify_ids_and_refuse_conflicts() {
        let mut registrar = PartRegistrar::new("demo");
        registrar.block_alias("old", "new").unwrap();
        registrar.block_alias("demo:old", "demo:new").unwrap();
        registrar.item_alias("old", "minecraft:stick").unwrap();
        registrar
            .block_entity_type_alias("former:old", "new")
            .unwrap();
        let declared: Vec<_> = registrar
            .registry_aliases
            .iter()
            .map(|alias| (alias.registry, alias.from.as_str(), alias.to.as_str()))
            .collect();
        assert_eq!(
            declared,
            [
                (AliasRegistry::Block, "demo:old", "demo:new"),
                (AliasRegistry::Item, "demo:old", "minecraft:stick"),
                (AliasRegistry::BlockEntityType, "former:old", "demo:new"),
            ]
        );
        assert!(registrar.refused.is_empty());

        registrar.mod_id = "other";
        assert_eq!(
            registrar.block_alias("demo:old", "minecraft:stone"),
            Err(DeclarationError::Rejected {
                id: "demo:old".into(),
                reason: "already an alias of \"demo:new\"".into(),
            })
        );
        assert_eq!(
            registrar.item_alias("same", "other:same"),
            Err(DeclarationError::Rejected {
                id: "other:same".into(),
                reason: "an alias cannot name itself".into(),
            })
        );
        assert_eq!(
            registrar.item_alias("Bad", "new"),
            Err(DeclarationError::InvalidId {
                id: "other:Bad".into()
            })
        );
        assert_eq!(
            registrar.item_alias("fine", "demo:"),
            Err(DeclarationError::InvalidId { id: "demo:".into() })
        );
        assert_eq!(registrar.registry_aliases.len(), 3);
        assert_eq!(registrar.refused.len(), 4);
        assert_eq!(
            registrar.refused[0],
            "mod other minecraft:block alias declaration refused: \"demo:old\": already an alias of \"demo:new\""
        );
    }

    #[test]
    fn an_alias_of_a_built_in_entry_is_refused_in_its_own_registry() {
        super::super::shared::tests::with_builtin_part_registry(
            "minecraft:item",
            "minecraft:stick",
            || {
                let mut registrar = PartRegistrar::new("demo");
                assert_eq!(
                    registrar.item_alias("minecraft:stick", "new"),
                    Err(DeclarationError::Rejected {
                        id: "minecraft:stick".into(),
                        reason: "already a built-in minecraft:item entry".into(),
                    })
                );
                registrar.block_alias("minecraft:stick", "new").unwrap();
            },
        );
    }

    #[test]
    fn a_refused_mod_leaves_no_alias_behind() {
        let mut registrar = PartRegistrar::new("demo");
        registrar.item_alias("kept", "minecraft:stick").unwrap();
        let rollback = registrar.registration_checkpoint();
        registrar.item_alias("dropped", "minecraft:stick").unwrap();
        rollback(&mut registrar);
        let kept: Vec<_> = registrar
            .registry_aliases
            .iter()
            .map(|alias| alias.from.as_str())
            .collect();
        assert_eq!(kept, ["demo:kept"]);
    }
}
