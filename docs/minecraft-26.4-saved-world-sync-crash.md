# 26.4 saved-world entity synchronization crash

A saved-world load previously failed with `synced slot 20 is missing or holds another type`. The 26.4 Zombie synchronized-data declaration adds a Frostbite-conversion field at slot 19. Zombie Villager extends Zombie, so its fields follow at slots 20–22. Sunrise had not advanced those derived fields, which could expose the wrong type at slot 20.

The entity layout now matches vanilla. The `zombie_villager_slots_follow_the_26_4_zombie_data_layout` regression checks the wire types and distinct values at slots 19, 20, and 22. The focused regression passed.

A copied save containing a persistent Zombie Villager loaded and reported that entity without reproducing the slot-20 panic. The original affected save was unavailable, so recovery of that save remains unverified. A copied save test does not establish the root cause for every earlier world-load failure.
