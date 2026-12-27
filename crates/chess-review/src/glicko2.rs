use serde::{Deserialize, Serialize};

const SCALE: f64 = 173.7178;
const TAU: f64 = 0.5;
const EPSILON: f64 = 1e-6;

#[derive(Copy, Clone, Debug, Serialize, Deserialize)]
pub struct Glicko2Rating {
    pub rating: f64,
    pub rd: f64,
    pub volatility: f64,
}

impl Default for Glicko2Rating {
    fn default() -> Self {
        Self {
            rating: 1200.0,
            rd: 200.0,
            volatility: 0.06,
        }
    }
}

#[derive(Copy, Clone, Debug)]
pub struct MatchOutcome {
    pub opponent: Glicko2Rating,
    /// `1.0` win, `0.5` draw, `0.0` loss
    pub score: f64,
}

#[inline]
fn g(phi: f64) -> f64 {
    1.0 / (1.0 + 3.0 * phi * phi / (std::f64::consts::PI * std::f64::consts::PI)).sqrt()
}

#[inline]
fn e(mu: f64, mu_j: f64, phi_j: f64) -> f64 {
    1.0 / (1.0 + (-g(phi_j) * (mu - mu_j)).exp())
}

/// Official Glickman Glicko-2 rating update using the Illinois root-finding method.
pub fn update_glicko2(player: Glicko2Rating, games: &[MatchOutcome]) -> Glicko2Rating {
    let mu = (player.rating - 1500.0) / SCALE;
    let phi = (player.rd / SCALE).clamp(30.0 / SCALE, 350.0 / SCALE);
    let sigma = player.volatility.clamp(0.01, 0.25);

    if games.is_empty() {
        let phi_star = (phi * phi + sigma * sigma).sqrt();
        return Glicko2Rating {
            rating: player.rating,
            rd: (phi_star * SCALE).clamp(30.0, 350.0),
            volatility: sigma,
        };
    }

    let mut v_inv = 0.0f64;
    let mut delta_sum = 0.0f64;

    for g_out in games {
        let mu_j = (g_out.opponent.rating - 1500.0) / SCALE;
        let phi_j = (g_out.opponent.rd / SCALE).clamp(30.0 / SCALE, 350.0 / SCALE);
        let g_val = g(phi_j);
        let e_val = e(mu, mu_j, phi_j);
        v_inv += g_val * g_val * e_val * (1.0 - e_val);
        delta_sum += g_val * (g_out.score - e_val);
    }

    let v = 1.0 / v_inv.max(1e-9);
    let delta = v * delta_sum;

    let a = (sigma * sigma).ln();
    let f = |x: f64| -> f64 {
        let ex = x.exp();
        let num = ex * (delta * delta - phi * phi - v - ex);
        let den = 2.0 * (phi * phi + v + ex).powi(2);
        (num / den) - ((x - a) / (TAU * TAU))
    };

    let mut big_a = a;
    let mut big_b = if delta * delta > phi * phi + v {
        (delta * delta - phi * phi - v).ln()
    } else {
        let mut k = 1.0f64;
        while f(a - k * TAU) < 0.0 && k < 50.0 {
            k += 1.0;
        }
        a - k * TAU
    };

    let mut f_a = f(big_a);
    let mut f_b = f(big_b);

    for _ in 0..100 {
        if (big_b - big_a).abs() <= EPSILON {
            break;
        }
        let big_c = big_a + (big_a - big_b) * f_a / (f_b - f_a);
        let f_c = f(big_c);
        if f_c * f_b <= 0.0 {
            big_a = big_b;
            f_a = f_b;
        } else {
            f_a /= 2.0;
        }
        big_b = big_c;
        f_b = f_c;
    }

    let sigma_prime = (big_a / 2.0).exp().clamp(0.01, 0.25);
    let phi_star = (phi * phi + sigma_prime * sigma_prime).sqrt();
    let phi_prime = 1.0 / ((1.0 / (phi_star * phi_star)) + (1.0 / v)).sqrt();
    let mu_prime = mu + phi_prime * phi_prime * delta_sum;

    Glicko2Rating {
        rating: (mu_prime * SCALE + 1500.0).clamp(100.0, 3500.0),
        rd: (phi_prime * SCALE).clamp(30.0, 350.0),
        volatility: sigma_prime,
    }
}
