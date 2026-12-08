use crate::game::{Game, Input, Outcome, TICK_MS};
use crate::ground::{self, Plane, Terrain};
use crate::trail::Trail;

// Documented outer visibility distance for creatures, in GW scene units.
const TARGET_VISIBILITY: f32 = 5020.;

#[derive(Default)]
pub struct AutoAttack {
    pub active: bool,
    route: Trail,
    destination: Option<Plane>,
}

impl AutoAttack {
    pub fn begin(&mut self, game: &Game) -> bool {
        self.active = !game.peaceful && game.outcome == Outcome::Active && game.range() <= TARGET_VISIBILITY && game.vitals().actors[game.selected+1].alive();
        self.active
    }

    pub fn cancel(&mut self, game: &mut Game) -> Result<(), String> {
        if self.active { game.cancel_sword()?; }
        *self = Self::default();
        Ok(())
    }

    pub fn tick(&mut self, game: &mut Game, terrain: &Terrain) -> Result<Option<String>, String> {
        let mut input = Input::default();
        if !game.peaceful && game.outcome == Outcome::Active && game.healing_until.is_none() {
            if game.in_sword_range() {
                self.destination = None;
                input.attack = game.vitals().pending.is_none() && game.next_attack_ready() <= game.now + TICK_MS;
            } else {
                let here = ground::horizontal(game.player.position);
                let target = ground::horizontal(game.enemy.position);
                if self.destination.is_none_or(|old| ground::distance(old, target) > 48.) || !self.route.active() {
                    if game.campaign {
                        match Trail::to_ground(terrain, here, target) {
                            Ok(route) => self.route = route,
                            Err(message) => {
                                self.cancel(game)?;
                                game.step(terrain, input)?;
                                return Ok(Some(message));
                            }
                        }
                    } else {
                        self.route = Trail::from_points(vec![target]);
                    }
                    self.destination = Some(target);
                }
                input.movement = self.route.movement(here);
            }
        }
        game.step(terrain, input)?;
        if game.peaceful || game.outcome != Outcome::Active || !game.vitals().actors[game.selected+1].alive() {
            *self = Self::default();
        } else if input.movement != [0.; 2] && !game.player.moving && !game.in_sword_range() {
            self.cancel(game)?;
            return Ok(Some("No passable route to target.".into()));
        }
        Ok(None)
    }
}
