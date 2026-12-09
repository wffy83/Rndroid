// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The original SpringForce analytical integrator. No independent timing source.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_handler_runtime::CallbackFailure;

/// Same SpringForce fields, retained by its original SpringAnimation.
pub struct SpringForce {
    natural_frequency: f64,
    pub(in crate::native_dynamic_animation) damping_ratio: f64,
    initialized: bool,
    value_threshold: f64,
    velocity_threshold: f64,
    gamma_plus: f64,
    gamma_minus: f64,
    damped_frequency: f64,
    final_position: f64,
}

impl Default for SpringForce {
    fn default() -> Self {
        Self { natural_frequency: 1500f64.sqrt(), damping_ratio: 0.5,
            initialized: false, value_threshold: 0.0, velocity_threshold: 0.0,
            gamma_plus: 0.0, gamma_minus: 0.0, damped_frequency: 0.0,
            final_position: f64::MAX }
    }
}
impl SpringForce {
    /// Original no-argument constructor leaves final position UNSET.
    pub fn new() -> Self { Self::default() }

    /// Original constructor assigns the supplied float to the double field.
    pub fn with_final_position(position: f32) -> Self {
        let mut force = Self::new();
        force.final_position = f64::from(position);
        force
    }

    /// Original positive check does not add a finite/NaN test.
    pub fn set_stiffness(&mut self, stiffness: f32) -> Result<(), CallbackFailure> {
        if stiffness <= 0.0 {
            return Err(super::illegal_argument("Spring stiffness constant must be positive."));
        }
        self.natural_frequency = f64::from(stiffness).sqrt();
        self.initialized = false;
        Ok(())
    }

    /// Original negative check; NaN remains accepted by that check.
    pub fn set_damping_ratio(&mut self, damping: f32) -> Result<(), CallbackFailure> {
        if damping < 0.0 {
            return Err(super::illegal_argument("Damping ratio must be non-negative"));
        }
        self.damping_ratio = f64::from(damping);
        self.initialized = false;
        Ok(())
    }

    /// Original setter changes neither initialized nor the intermediate coefficients.
    pub fn set_final_position(&mut self, position: f32) {
        self.final_position = f64::from(position);
    }

    /// Original float projection, including UNSET overflowing to infinity.
    pub fn final_position(&self) -> f32 { self.final_position as f32 }

    pub(in crate::native_dynamic_animation) fn set_value_threshold(&mut self, threshold: f64) {
        self.value_threshold = threshold.abs();
        self.velocity_threshold = self.value_threshold * (1000.0 / 16.0);
    }

    pub(in crate::native_dynamic_animation) fn is_at_equilibrium(&self, value: f32, velocity: f32) -> bool {
        f64::from(velocity.abs()) < self.velocity_threshold
            && f64::from((value - self.final_position()).abs()) < self.value_threshold
    }

    fn initialize(&mut self) -> Result<(), CallbackFailure> {
        if self.initialized { return Ok(()); }
        if self.final_position == f64::MAX {
            return Err(native_throwable_sdk::illegal_state_message(Some(&
                "Error: Final position of the spring must be set before the animation starts"
                    .to_utf16_vec())));
        }
        if self.damping_ratio > 1.0 {
            let root = (self.damping_ratio * self.damping_ratio - 1.0).sqrt();
            self.gamma_plus = -self.damping_ratio * self.natural_frequency
                + self.natural_frequency * root;
            self.gamma_minus = -self.damping_ratio * self.natural_frequency
                - self.natural_frequency * root;
        } else if self.damping_ratio >= 0.0 && self.damping_ratio < 1.0 {
            self.damped_frequency = self.natural_frequency
                * (1.0 - self.damping_ratio * self.damping_ratio).sqrt();
        }
        self.initialized = true;
        Ok(())
    }

    pub(in crate::native_dynamic_animation) fn update_values(&mut self, displacement: f64, velocity: f64,
        elapsed_millis: i64) -> Result<(f32, f32), CallbackFailure> {
        self.initialize()?;
        let seconds = elapsed_millis as f64 / 1000.0;
        let displacement = displacement - self.final_position;
        let (displacement, velocity) = if self.damping_ratio > 1.0 {
            let coefficient_b = (self.gamma_minus * displacement - velocity)
                / (self.gamma_minus - self.gamma_plus);
            let coefficient_a = displacement - coefficient_b;
            let minus = std::f64::consts::E.powf(self.gamma_minus * seconds);
            let plus = std::f64::consts::E.powf(self.gamma_plus * seconds);
            (coefficient_a * minus + coefficient_b * plus,
                coefficient_a * self.gamma_minus * minus
                    + coefficient_b * self.gamma_plus * plus)
        } else if self.damping_ratio == 1.0 {
            let coefficient_a = displacement;
            let coefficient_b = velocity + self.natural_frequency * displacement;
            let decay = std::f64::consts::E.powf(-self.natural_frequency * seconds);
            ((coefficient_a + coefficient_b * seconds) * decay,
                (coefficient_a + coefficient_b * seconds) * decay * -self.natural_frequency
                    + coefficient_b * decay)
        } else {
            let cosine = displacement;
            let sine = (1.0 / self.damped_frequency)
                * (self.damping_ratio * self.natural_frequency * displacement + velocity);
            let decay = std::f64::consts::E.powf(-self.damping_ratio
                * self.natural_frequency * seconds);
            let displacement = decay * (cosine * (self.damped_frequency * seconds).cos()
                + sine * (self.damped_frequency * seconds).sin());
            let velocity = displacement * -self.natural_frequency * self.damping_ratio
                + decay * (-self.damped_frequency * cosine
                    * (self.damped_frequency * seconds).sin()
                    + self.damped_frequency * sine * (self.damped_frequency * seconds).cos());
            (displacement, velocity)
        };
        Ok(((displacement + self.final_position) as f32, velocity as f32))
    }
}
