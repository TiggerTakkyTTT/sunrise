# Camels think with a brain

A camel and a camel husk now decide what to do with a brain, as in vanilla, and no longer with goals. `register_behaviors` runs on them when they are made and takes a behavior; before, it refused with `BehaviorRefusal::NoBrain`.

A camel has no vanilla goals any more, so `remove_goal("panic")` or `remove_goal("tempt")` finds nothing on it. A goal a mod adds in `register_goals` still runs.
