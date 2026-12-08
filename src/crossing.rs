use crate::ground::{subtract, Plane};

pub const GATE: Plane = [7378., 5429.];
// Registered from the first controllable Warrior frame. See ENTRY-SURVEY.md.
pub const WARRIOR_ENTRY: Plane = [9240., -1190.];
pub const ENTRY_BEARING_DEG: f32 = 35.;
pub const TOWN_CRIER: Plane = [9954.21, -472.19];
pub const TYDUS: Plane = [11694.64, 3440.12];
pub const VAN: Plane = [6123.73, 3952.56];
pub const SKALE: Plane = [4668., -3311.];
// These approach points bracket the observed transition. The trigger width is reconstructed.
pub const CITY_SIDE: Plane = [7518., 5569.];
pub const COUNTY_SIDE: Plane = [7238., 5289.];

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum Zone { City, County }

impl Zone {
    pub fn label(self) -> &'static str { match self {Self::City=>"Ascalon City · 148", Self::County=>"Lakeside County · 146"} }
    pub fn crossed(self, from: Plane, to: Plane) -> Option<Self> {
        let [x0,z0] = subtract(from,GATE);
        let [x1,z1] = subtract(to,GATE);
        let (a,b) = (x0+z0,x1+z1);
        let next = match self {
            Self::City if a > 0. && b <= 0. => Self::County,
            Self::County if a <= 0. && b > 0. => Self::City,
            _ => return None,
        };
        let t = a/(a-b);
        let lateral = ((x0-z0) + t*((x1-z1)-(x0-z0))) * std::f32::consts::FRAC_1_SQRT_2;
        (lateral.abs() <= 150.).then_some(next)
    }
}
#[cfg(test)] mod tests {
    use super::*;
    #[test] fn crossing_requires_direction_and_intersection_inside_the_gate() {
        assert_eq!(Zone::City.crossed(CITY_SIDE, COUNTY_SIDE), Some(Zone::County));
        assert_eq!(Zone::County.crossed(COUNTY_SIDE, CITY_SIDE), Some(Zone::City));
        assert_eq!(Zone::City.crossed(COUNTY_SIDE,CITY_SIDE), None);
        assert_eq!(Zone::City.crossed(CITY_SIDE,CITY_SIDE), None);
        assert_eq!(Zone::City.crossed([7800.,5429.],[7378.,5007.]),None);
        assert_eq!(Zone::City.crossed(CITY_SIDE,GATE), Some(Zone::County));
        assert_eq!(Zone::County.crossed(GATE,COUNTY_SIDE),None);
    }
}
