# The ender dragon breathes for the hooks, and end crystals travel

`living_breathe` is asked every tick for the ender dragon, and `living_drown` when it has run out of air, as `LivingEntity.baseTick` does in vanilla 26.3. The dragon takes no drowning damage, so `damage_amount` changes nothing for it; the bubbles do show. `entity_travel_to_dimension` is asked for an end crystal that goes through a portal or an End gateway. Before, the dragon's air never moved and crystals met no portal. The hooks' signatures are unchanged.
