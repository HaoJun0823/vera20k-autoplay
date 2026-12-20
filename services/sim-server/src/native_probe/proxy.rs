// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Experimental native House provisioning. Parking mode remains available;
//! foreign mode uses the feature-gated authority role without passive immunity.
//! The opt-in joint live fixture also uses the foreign role; legacy gameplay does not.
use vera20k_core::sim::{house_state::HouseState, intern::InternedId, runtime::SimRuntime};

#[derive(Debug, Clone)]
pub(crate) struct HomeProfile {
    pub name: String,
    pub country: String,
    pub side: i32,
    pub tech: i32,
}

impl HomeProfile {
    pub(crate) fn read(runtime: &SimRuntime) -> Result<Self, String> {
        let sim = &runtime.simulation;
        let owner = sim.session().current_house().ok_or("missing source home")?;
        Self::read_house(runtime,owner)
    }

    pub(crate) fn read_house(runtime:&SimRuntime,owner:InternedId)->Result<Self,String>{
        let sim=&runtime.simulation;
        let house = sim.houses().get(&owner).ok_or("missing source House")?;
        let country = house.country().ok_or("source home has no country")?;
        if house.multiplay_passive() || house.is_defeated() {
            return Err("source home is not active".into());
        }
        Ok(Self {
            name: sim.resolve(owner).to_owned(),
            country: sim.resolve(country).to_owned(),
            side: house.side_index(),
            tech: house.tech_level(),
        })
    }
}

#[derive(Debug)]
pub(crate) struct NativeProxy {
    pub foreign: bool,
    pub id: InternedId,
    pub name: String,
    pub local_home: String,
    pub profile: HomeProfile,
    pub houses_before: usize,
}

impl NativeProxy {
    pub(crate) fn provision(runtime: &mut SimRuntime, player: usize, profile: HomeProfile, foreign: bool) -> Result<Self, String> {
        let name = format!("VERA_FED_PROXY_{player}");
        let sim = &mut runtime.simulation;
        let local = sim.session().current_house().ok_or("missing destination home")?;
        let local_home = sim.resolve(local).to_owned();
        if sim.interner().get(&name).is_some() {
            return Err("reserved proxy name already interned".into());
        }
        let rules = &runtime.resources.rules;
        if rules.country_index(&profile.country).is_none()
            || rules.country_side_index_raw(&profile.country) != Some(profile.side) {
            return Err("destination rules do not resolve source country/side".into());
        }
        let houses_before = sim.houses().len();
        let country = sim.intern(&profile.country);
        let id = sim.intern(&name);
        let mut house = HouseState::new(id, profile.side, Some(country), false, 0, profile.tech);
        house.project_country_mults(rules, sim.interner());
        if foreign {
            if !house.mark_federation_foreign() {return Err("foreign role refused".into());}
        } else {
            house.make_multiplay_passive();
        }
        sim.register_house(house);
        let proxy = Self { foreign, id, name, local_home, profile, houses_before };
        proxy.verify(runtime)?;
        if runtime.simulation.entities().iter_sorted().any(|(_, actor)| actor.owner() == id) {
            return Err("new proxy unexpectedly owns existing actors".into());
        }
        Ok(proxy)
    }

    pub(crate) fn verify(&self, runtime: &SimRuntime) -> Result<(), String> {
        let sim = &runtime.simulation;
        let local = sim.session().current_house().ok_or("missing destination home")?;
        let house = sim.houses().get(&self.id).ok_or("missing native proxy")?;
        let wallet = house.economy();
        if local == self.id || sim.resolve(local) != self.local_home
            || sim.resolve(self.id) != self.name || sim.houses().len() != self.houses_before + 1
            || house.is_human() || house.player_control() || house.bot_seat()
            || house.multiplay_passive() == self.foreign || house.federation_foreign()!=self.foreign || house.is_defeated()
            || house.side_index() != self.profile.side || house.tech_level() != self.profile.tech
            || house.country().map(|id| sim.resolve(id)) != Some(self.profile.country.as_str())
            || wallet.credits() != 0 || wallet.available_money() != 0 || wallet.spent_credits() != 0 {
            return Err("native diagnostic proxy identity, role or wallet invariant failed".into());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn foreign_role_does_not_use_passive_or_human_flags() {
        let mut house=HouseState::new(InternedId::from_index(1),0,None,false,0,10);
        assert!(!house.federation_foreign());
        assert!(house.mark_federation_foreign());
        assert!(house.federation_foreign());
        assert!(!house.multiplay_passive());
        assert!(!house.is_human());
        assert!(!house.player_control());
        let mut passive=HouseState::new(InternedId::from_index(2),0,None,false,0,10);
        passive.make_multiplay_passive();
        assert!(!passive.mark_federation_foreign());
        let mut human=HouseState::new(InternedId::from_index(3),0,None,true,0,10);
        assert!(!human.mark_federation_foreign());
    }
}
