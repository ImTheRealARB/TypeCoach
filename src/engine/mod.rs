//! Skill model v2: the "brain" that decides what you should practise.
//!
//! - `biomech`: physics priors (how hard a key or motion is for anyone).
//! - `skill`: what we have measured about *you* (timing, accuracy, memory, unlocks,
//!   and the focus-density controller).
//! - `priority`: return on practice (which items cost you the most WPM).
//! - `migrate`: one-time warm start from v1 data.

pub mod biomech;
pub mod migrate;
pub mod priority;
pub mod skill;
