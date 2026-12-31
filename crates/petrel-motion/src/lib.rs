// SPDX-License-Identifier: GPL-3.0-or-later
//! Springs and finger motion. Times are in seconds and velocities in units per second.

#![forbid(unsafe_code)]

use std::collections::VecDeque;
use std::f64::consts::TAU;

/// One value moving towards a target.
#[derive(Debug, Clone, Copy)]
pub struct Spring {
    value: f64,
    velocity: f64,
    target: f64,
    omega: f64,
    damping: f64,
    held: bool,
}

impl Spring {
    /// Starts at rest. Response is the period without damping.
    /// A damping ratio of 1 reaches the target from rest without overshoot.
    pub fn new(value: f64, response: f64, damping: f64) -> Self {
        let mut spring = Self {
            value: 0.0,
            velocity: 0.0,
            target: 0.0,
            omega: TAU,
            damping: 1.0,
            held: false,
        };
        spring.jump(value);
        spring.tune(response, damping);
        spring
    }

    /// The current position.
    pub fn value(&self) -> f64 {
        self.value
    }

    /// The current speed with its direction.
    pub fn velocity(&self) -> f64 {
        self.velocity
    }

    /// The position to come to rest at.
    pub fn target(&self) -> f64 {
        self.target
    }

    /// Changes the destination without interrupting motion.
    pub fn set_target(&mut self, target: f64) {
        if target.is_finite() {
            self.target = target;
        }
    }

    /// Changes the response and damping without interrupting motion.
    /// Ignores invalid settings. The initial defaults are one second and critical damping.
    pub fn tune(&mut self, response: f64, damping: f64) {
        let omega = TAU / response;
        if omega.is_finite() && omega > 0.0 && damping.is_finite() && damping >= 0.0 {
            self.omega = omega;
            self.damping = damping;
        }
    }

    /// Moves straight to a new target and stops.
    pub fn jump(&mut self, value: f64) {
        if value.is_finite() {
            self.target = value;
            self.value = value;
            self.velocity = 0.0;
            self.held = false;
        }
    }

    /// Follows the finger until release. Keeps the target.
    pub fn hold(&mut self, value: f64) {
        if value.is_finite() {
            self.value = value;
            self.velocity = 0.0;
            self.held = true;
        }
    }

    /// Lets the spring move with the finger's last velocity.
    pub fn release(&mut self, velocity: f64) {
        self.held = false;
        self.velocity = if velocity.is_finite() { velocity } else { 0.0 };
    }

    /// Advances by dt seconds. Ignores nonpositive and nonfinite intervals.
    pub fn advance(&mut self, dt: f64) {
        if self.held || !dt.is_finite() || dt <= 0.0 {
            return;
        }

        // In units of 1/omega the equation is x'' + 2 d x' + x = 0.
        let t = self.omega * dt;
        let d = self.damping;
        let x = self.value - self.target;
        let v = self.velocity / self.omega;

        // c and s are the two terms in the exact solution, including decay.
        let (c, s) = if d < 1.0 {
            let w = ((1.0 - d) * (1.0 + d)).sqrt();
            let phase = if t.is_finite() {
                w * t
            } else {
                w * self.omega * (dt % (TAU / (w * self.omega)))
            };
            let decay = (-(d * self.omega) * dt).exp();
            let (sin, cos) = phase.sin_cos();
            (decay * cos, decay * sin / w)
        } else if d == 1.0 {
            if !t.is_finite() {
                self.jump(self.target);
                return;
            }
            let decay = (-t).exp();
            (decay, t * decay)
        } else {
            // Use the two decaying exponentials to avoid overflow in cosh.
            let w = ((d - 1.0) * (d + 1.0)).sqrt();
            let slow = (-t / (d + w)).exp();
            let fast = (-(d + w) * t).exp();
            let s = -slow * (-2.0 * w * t).exp_m1() / (2.0 * w);
            ((slow + fast) * 0.5, s)
        };

        let value = self.target + (c + d * s) * x + s * v;
        let velocity = self.omega * ((c - d * s) * v - s * x);
        if value.is_finite() && velocity.is_finite() {
            self.value = value;
            self.velocity = velocity;
        } else {
            self.jump(self.target);
        }
    }

    /// Stops exactly at the target when all remaining motion is below the visible difference.
    pub fn settled(&mut self, difference: f64) -> bool {
        // The spring's energy can only decrease. Bound even the next swing.
        let amplitude = (self.value - self.target).hypot(self.velocity / self.omega);
        if !self.held && difference.is_finite() && amplitude <= difference {
            self.jump(self.target);
            true
        } else {
            false
        }
    }
}

const WINDOW: f64 = 0.050;

/// Samples from one finger during one drag.
#[derive(Debug, Default)]
pub struct VelocityTracker {
    samples: VecDeque<(f64, f64)>,
}

impl VelocityTracker {
    /// Starts with no samples.
    pub fn new() -> Self {
        Self::default()
    }

    /// Records a position. A repeated time replaces the last position.
    pub fn add(&mut self, time: f64, position: f64) {
        if !time.is_finite() || !position.is_finite() {
            return;
        }
        if let Some(&(last, _)) = self.samples.back() {
            if time < last {
                return;
            }
            if time == last {
                self.samples.pop_back();
            }
        }
        while self
            .samples
            .front()
            .is_some_and(|&(t, _)| time - t > WINDOW)
        {
            self.samples.pop_front();
        }
        self.samples.push_back((time, position));
    }

    /// Fits a line to the last 50 ms, going back only as far as the last reversal.
    /// Pass the lift time even if the finger stopped sending samples.
    pub fn velocity(&self, time: f64) -> f64 {
        let Some(&(last, end)) = self.samples.back() else {
            return 0.0;
        };
        if !(0.0..=WINDOW).contains(&(time - last)) {
            return 0.0;
        }

        let mut previous = end;
        let mut direction = 0.0;
        let (mut sum_t, mut sum_x, mut sum_tt, mut sum_tx) = (0.0, 0.0, 0.0, 0.0);
        let mut n = 0.0;
        for &(t, x) in self.samples.iter().rev() {
            let delta = previous - x;
            if time - t > WINDOW || delta * direction < 0.0 {
                break;
            }
            if delta != 0.0 {
                direction = delta.signum();
            }
            previous = x;

            // Keep the sums small even when timestamps have a large offset.
            let t = t - last;
            let x = x - end;
            n += 1.0;
            sum_t += t;
            sum_x += x;
            sum_tt += t * t;
            sum_tx += t * x;
        }
        let spread = n * sum_tt - sum_t * sum_t;
        if spread <= 0.0 {
            return 0.0;
        }
        let slope = (n * sum_tx - sum_t * sum_x) / spread;
        if slope.is_finite() { slope } else { 0.0 }
    }
}

/// Distance left in a flick. Deceleration is the fraction of speed kept each millisecond.
pub fn project(velocity: f64, deceleration: f64) -> f64 {
    if velocity.is_finite() && (0.0..1.0).contains(&deceleration) {
        velocity / 1000.0 * deceleration / (1.0 - deceleration)
    } else {
        0.0
    }
}

/// Softens a drag past an edge, up to the size of the view.
pub fn rubber_band(overshoot: f64, size: f64) -> f64 {
    if size <= 0.0 || !size.is_finite() || overshoot.is_nan() {
        return 0.0;
    }
    let distance = 0.55 * overshoot.abs();
    // distance * size / (distance + size), without overflowing the product.
    let smaller = distance.min(size);
    (smaller / (1.0 + smaller / distance.max(size))).copysign(overshoot)
}

/// The closest finite snap point. The first wins a tie.
pub fn nearest(points: &[f64], value: f64) -> Option<f64> {
    if !value.is_finite() {
        return None;
    }
    points
        .iter()
        .copied()
        .filter(|p| p.is_finite())
        .min_by(|a, b| (a - value).abs().total_cmp(&(b - value).abs()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f64, b: f64) {
        assert!((a - b).abs() < 1e-6, "{a} and {b} differ");
    }

    #[test]
    fn frame_rate_does_not_change_the_motion() {
        for damping in [0.0, 0.5, 0.999999, 1.0, 1.000001, 2.0] {
            let mut start = Spring::new(30.0, 0.7, damping);
            start.set_target(-15.0);
            start.release(120.0);
            let mut once = start;
            once.advance(0.25);
            for hz in [60, 120] {
                let mut spring = start;
                for _ in 0..hz / 4 {
                    spring.advance(1.0 / hz as f64);
                }
                close(spring.value(), once.value());
                close(spring.velocity(), once.velocity());
            }
        }
    }

    #[test]
    fn response_is_the_undamped_period() {
        let mut spring = Spring::new(1.0, 0.5, 0.0);
        spring.set_target(0.0);
        spring.advance(0.125);
        close(spring.value(), 0.0);
        close(spring.velocity(), -TAU / 0.5);
        spring.advance(0.375);
        close(spring.value(), 1.0);
        close(spring.velocity(), 0.0);
    }

    #[test]
    fn critical_damping_approaches_from_one_side() {
        let mut spring = Spring::new(0.0, 0.4, 1.0);
        spring.set_target(1.0);
        for _ in 0..360 {
            let before = spring.value();
            spring.advance(1.0 / 120.0);
            assert!((before..=1.0).contains(&spring.value()));
        }
        close(spring.value(), 1.0);
    }

    #[test]
    fn retargeting_and_tuning_keep_motion() {
        let mut spring = Spring::new(0.0, 0.5, 0.8);
        spring.set_target(10.0);
        spring.advance(0.1);
        let before = spring;
        assert!(spring.velocity() > 0.0);
        spring.set_target(-10.0);
        spring.tune(0.7, 1.5);
        assert_eq!(spring.value(), before.value());
        assert_eq!(spring.velocity(), before.velocity());
        spring.advance(2.0);
        assert!(spring.value() < 0.0);
    }

    #[test]
    fn the_finger_has_control_until_release() {
        let mut spring = Spring::new(1.0, 0.4, 0.6);
        spring.hold(8.0);
        spring.advance(0.5);
        assert_eq!(spring.value(), 8.0);
        assert_eq!(spring.velocity(), 0.0);
        assert_eq!(spring.target(), 1.0);
        spring.release(50.0);
        spring.advance(0.01);
        assert!(spring.value() > 8.0);
        spring.jump(4.0);
        assert_eq!(spring.value(), 4.0);
        assert_eq!(spring.target(), 4.0);
        assert_eq!(spring.velocity(), 0.0);
    }

    #[test]
    fn stops_exactly_when_motion_is_small() {
        let mut spring = Spring::new(5.0, 0.5, 0.8);
        spring.release(100.0);
        assert!(!spring.settled(0.1));
        spring.advance(0.7);
        assert_ne!(spring.value(), 5.0);
        assert!(spring.settled(0.1));
        assert_eq!(spring.value(), 5.0);
        assert_eq!(spring.velocity(), 0.0);
    }

    #[test]
    fn bad_intervals_leave_finite_motion() {
        for damping in [0.0, 0.7, 1.0, 2.0] {
            let mut spring = Spring::new(2.0, 0.5, damping);
            spring.set_target(10.0);
            for dt in [0.0, -1.0, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
                spring.advance(dt);
                assert_eq!(spring.value(), 2.0);
                assert_eq!(spring.velocity(), 0.0);
            }
            spring.advance(f64::MAX);
            assert!(spring.value().is_finite());
            assert!(spring.velocity().is_finite());
            if damping > 0.0 {
                assert!(spring.settled(0.0));
            }
        }
    }

    #[test]
    fn fits_positions_and_ignores_old_times() {
        let mut finger = VelocityTracker::new();
        assert_eq!(finger.velocity(0.0), 0.0);
        finger.add(0.0, -100.0);
        finger.add(0.1, 0.0);
        finger.add(0.11, 99.0);
        finger.add(0.11, 2.0);
        finger.add(0.105, 50.0);
        finger.add(0.13, 3.0);
        close(finger.velocity(0.13), 650.0 / 7.0);
        assert_eq!(finger.velocity(0.181), 0.0);
        finger.add(0.19, 3.0);
        assert_eq!(finger.velocity(0.19), 0.0);
    }

    #[test]
    fn a_last_moment_reversal_wins() {
        let mut finger = VelocityTracker::new();
        for (i, x) in [0.0, 10.0, 20.0, 30.0, 28.0].into_iter().enumerate() {
            finger.add(i as f64 * 0.01, x);
        }
        close(finger.velocity(0.04), -200.0);
    }

    #[test]
    fn projects_a_flick_to_a_snap_point() {
        let distance = project(-1000.0, 0.998);
        close(distance, -499.0);
        assert_eq!(nearest(&[200.0, -500.0, 0.0], distance), Some(-500.0));
        assert_eq!(nearest(&[2.0, 0.0], 1.0), Some(2.0));
        assert_eq!(nearest(&[], 1.0), None);
        assert_eq!(project(10.0, 1.0), 0.0);
    }

    #[test]
    fn resistance_grows_on_both_edges() {
        close(rubber_band(1e-6, 100.0) / 1e-6, 0.55);
        let mut previous = 0.0;
        for x in [0.0, 1.0, 20.0, 1000.0, f64::MAX] {
            let y = rubber_band(x, 100.0);
            assert_eq!(rubber_band(-x, 100.0), -y);
            assert!((previous..=100.0).contains(&y));
            previous = y;
        }
    }
}
