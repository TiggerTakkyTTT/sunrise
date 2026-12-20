//! Water-entry sound, particles and game event, with native random draw order.
use std::fmt;
use sunrise_core::{geometry::Vec3, position::BlockPos};
#[derive(Clone, Copy, Debug)]
pub enum SplashParticle {
    Bubble,
    Splash,
}
pub trait WaterSplashWorld {
    type Error;
    type Entity: Copy + PartialEq;
    type Sound: Copy;
    fn this_entity(&self) -> Self::Entity;
    fn controlling_passenger(&mut self) -> Result<Option<Self::Entity>, Self::Error>;
    fn velocity(&mut self, entity: Self::Entity) -> Result<Vec3, Self::Error>;
    fn splash_sound(&mut self, high_speed: bool) -> Result<Self::Sound, Self::Error>;
    fn random_float(&mut self) -> Result<f32, Self::Error>;
    fn random_double(&mut self) -> Result<f64, Self::Error>;
    fn play_sound(
        &mut self,
        sound: Self::Sound,
        volume: f32,
        pitch: f32,
    ) -> Result<(), Self::Error>;
    fn position(&self) -> Vec3;
    /// Surface of the last water cell visited by the entity fluid interaction,
    /// as `Entity.doWaterSplashEffect` reads from `getFluidPos(WATER)`.
    fn water_surface_y(&self) -> Option<f64>;
    /// `Entity.doWaterSplashEffect` fallback: the fluid height at the entity's
    /// block position when the interaction has no tracked water position.
    fn fallback_water_surface_y(&mut self, position: BlockPos) -> Result<f64, Self::Error>;
    fn width(&self) -> f32;
    fn particle(
        &mut self,
        kind: SplashParticle,
        position: Vec3,
        velocity: Vec3,
    ) -> Result<(), Self::Error>;
    fn splash_event(&mut self) -> Result<(), Self::Error>;
}
#[derive(Debug)]
pub enum SplashError<E> {
    World(E),
    BudgetExceeded,
}
impl<E: fmt::Display> fmt::Display for SplashError<E> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::World(e) => e.fmt(f),
            Self::BudgetExceeded => f.write_str("water splash particle budget exceeded"),
        }
    }
}
impl<E: std::error::Error + 'static> std::error::Error for SplashError<E> {}
pub fn water_splash<W: WaterSplashWorld>(
    world: &mut W,
    mut budget: usize,
) -> Result<(), SplashError<W::Error>> {
    let source = world
        .controlling_passenger()
        .map_err(SplashError::World)?
        .unwrap_or(world.this_entity());
    let scale = if source == world.this_entity() {
        0.2f32
    } else {
        0.9f32
    };
    let velocity = world.velocity(source).map_err(SplashError::World)?;
    let energy = velocity.x * velocity.x * f64::from(0.2f32)
        + velocity.y * velocity.y
        + velocity.z * velocity.z * f64::from(0.2f32);
    let volume = energy.sqrt() as f32 * scale;
    let volume = if volume.is_nan() {
        volume
    } else {
        1.0f32.min(volume)
    };
    let sound = world
        .splash_sound(volume.is_nan() || volume >= 0.25)
        .map_err(SplashError::World)?;
    let pitch = 1.0
        + (world.random_float().map_err(SplashError::World)?
            - world.random_float().map_err(SplashError::World)?)
            * 0.4;
    world
        .play_sound(sound, volume, pitch)
        .map_err(SplashError::World)?;
    // `Entity.doWaterSplashEffect` reads dimensions once before either particle loop.
    let width = world.width();
    let particle_limit = 1.0 + width * 20.0;
    let surface = match world.water_surface_y() {
        Some(surface) => surface,
        None => {
            let position = BlockPos::containing(world.position());
            world
                .fallback_water_surface_y(position)
                .map_err(SplashError::World)?
        }
    };
    let surface = f64::from(surface as f32);
    for kind in [SplashParticle::Bubble, SplashParticle::Splash] {
        let mut i = 0i32;
        while (i as f32) < particle_limit {
            if budget == 0 {
                return Err(SplashError::BudgetExceeded);
            }
            budget -= 1;
            let dx =
                (world.random_double().map_err(SplashError::World)? * 2.0 - 1.0) * f64::from(width);
            let dz =
                (world.random_double().map_err(SplashError::World)? * 2.0 - 1.0) * f64::from(width);
            let position = Vec3::new(world.position().x + dx, surface, world.position().z + dz);
            let particle_velocity = match kind {
                SplashParticle::Bubble => Vec3::new(
                    velocity.x,
                    velocity.y
                        - world.random_double().map_err(SplashError::World)? * f64::from(0.2f32),
                    velocity.z,
                ),
                SplashParticle::Splash => velocity,
            };
            world
                .particle(kind, position, particle_velocity)
                .map_err(SplashError::World)?;
            i = i.wrapping_add(1);
        }
    }
    world.splash_event().map_err(SplashError::World)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct SplashWorld {
        width: f32,
        shrink_width_on_first_particle: bool,
        surface: Option<f64>,
        fallback_surface: f64,
        particles: Vec<(SplashParticle, Vec3, Vec3)>,
    }
    impl WaterSplashWorld for SplashWorld {
        type Error = std::convert::Infallible;
        type Entity = ();
        type Sound = ();
        fn this_entity(&self) {}
        fn controlling_passenger(&mut self) -> Result<Option<()>, Self::Error> {
            Ok(None)
        }
        fn velocity(&mut self, _: ()) -> Result<Vec3, Self::Error> {
            Ok(Vec3::ZERO)
        }
        fn splash_sound(&mut self, _: bool) -> Result<(), Self::Error> {
            Ok(())
        }
        fn random_float(&mut self) -> Result<f32, Self::Error> {
            Ok(0.5)
        }
        fn random_double(&mut self) -> Result<f64, Self::Error> {
            Ok(0.5)
        }
        fn play_sound(&mut self, _: (), _: f32, _: f32) -> Result<(), Self::Error> {
            Ok(())
        }
        fn position(&self) -> Vec3 {
            Vec3::new(0.5, 10.75, 0.5)
        }
        fn water_surface_y(&self) -> Option<f64> {
            self.surface
        }
        fn fallback_water_surface_y(&mut self, _: BlockPos) -> Result<f64, Self::Error> {
            Ok(self.fallback_surface)
        }
        fn width(&self) -> f32 {
            self.width
        }
        fn particle(
            &mut self,
            kind: SplashParticle,
            position: Vec3,
            velocity: Vec3,
        ) -> Result<(), Self::Error> {
            self.particles.push((kind, position, velocity));
            if self.shrink_width_on_first_particle && self.particles.len() == 1 {
                self.width = 0.0;
            }
            Ok(())
        }
        fn splash_event(&mut self) -> Result<(), Self::Error> {
            Ok(())
        }
    }

    #[test]
    fn splash_particles_use_the_tracked_flowing_water_surface() {
        let mut world = SplashWorld {
            width: 0.25,
            shrink_width_on_first_particle: false,
            surface: Some(4.0 + 2.0 / 9.0),
            fallback_surface: 0.0,
            particles: Vec::new(),
        };
        water_splash(&mut world, 100).unwrap();
        assert_eq!(world.particles.len(), 12);
        assert!(world.particles.iter().all(|(_, position, _)| {
            position.y.to_bits() == f64::from(4.0_f32 + 2.0_f32 / 9.0_f32).to_bits()
        }));
    }

    #[test]
    fn particle_count_uses_width_captured_before_particle_emission() {
        let mut world = SplashWorld {
            width: 0.25,
            shrink_width_on_first_particle: true,
            surface: Some(4.0 + 2.0 / 9.0),
            fallback_surface: 0.0,
            particles: Vec::new(),
        };
        water_splash(&mut world, 100).unwrap();
        assert_eq!(world.particles.len(), 12);
    }

    #[test]
    fn missing_tracked_surface_uses_vanilla_block_position_fallback() {
        let fallback_surface = f64::from(80.0_f32 + 8.0_f32 / 9.0_f32);
        let mut world = SplashWorld {
            width: 0.25,
            shrink_width_on_first_particle: false,
            surface: None,
            fallback_surface,
            particles: Vec::new(),
        };
        water_splash(&mut world, 100).unwrap();
        assert_eq!(world.particles.len(), 12);
        assert!(
            world
                .particles
                .iter()
                .all(|(_, position, _)| position.y.to_bits() == fallback_surface.to_bits())
        );
    }
}
