//! Companion state and loading from Classic and NEXT cast records.

use super::classic_binary::{find_wid_optional, read_cast};
use super::*;

#[derive(Clone, Copy)]
pub(crate) enum CompanionStart {
    Now,
    CurrentRound,
    NextRound,
}

#[derive(Clone, Default)]
pub(crate) struct Companions(pub(super) Vec<Companion>);

impl serde::Serialize for Companions {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_seq(
            self.0
                .iter()
                .filter(|companion| !companion.state.status.vanished),
        )
    }
}

#[derive(Clone, serde::Serialize)]
pub(super) struct Companion {
    pub(super) id: u32,
    pub(super) name: String,
    #[serde(skip)]
    pub(super) profile: BattleProfile,
    #[serde(skip)]
    pub(super) state: CastState,
}

impl Companions {
    pub(super) fn get(&self, id: u32) -> Option<&Companion> {
        self.0
            .iter()
            .find(|companion| companion.id == id && !companion.state.status.vanished)
    }

    pub(super) fn state_mut(&mut self, id: u32) -> Result<&mut CastState, String> {
        self.0
            .iter_mut()
            .find(|companion| companion.id == id)
            .map(|companion| &mut companion.state)
            .ok_or_else(|| format!("classic companion {id} has left"))
    }

    pub(crate) fn contains(&self, id: i32) -> bool {
        u32::try_from(id).is_ok_and(|id| self.get(id).is_some())
    }

    pub(crate) fn selected_status(&self, id: u32) -> Option<(&MemberStatus, bool)> {
        let state = &self.get(id)?.state;
        Some((&state.status, state.coupons.contains_key("：Ｒ")))
    }

    pub(crate) fn name(&self, id: u32) -> Option<&str> {
        self.get(id).map(|cast| cast.name.as_str())
    }

    pub(crate) fn check_ability(&self, id: u32, check: event::AbilityCheck) -> Option<bool> {
        let cast = self.get(id)?;
        let aptitude = cast.profile.aptitude(check.physical, check.mental);
        Some(
            !cast.state.coupons.contains_key("：Ｒ")
                && check.roll(&cast.state.status, aptitude).unwrap_or(false),
        )
    }

    pub(crate) fn has_coupon(&self, id: u32, name: &str) -> Option<bool> {
        Some(self.get(id)?.state.coupons.contains_key(name))
    }

    pub(crate) fn change_selected_coupon(
        &mut self,
        id: u32,
        name: &str,
        value: Option<i32>,
    ) -> bool {
        if self.get(id).is_none() {
            return false;
        }
        let state = self.state_mut(id).expect("companion exists");
        event::change_classic_coupon(&mut state.coupons, name, value);
        true
    }

    pub(crate) fn change(&mut self, directory: &Path, id: i32, join: bool) -> Result<(), String> {
        let Ok(cast_id) = u32::try_from(id) else {
            return Ok(());
        };
        self.change_in_format(directory, cast_id, join, true)
    }

    pub(crate) fn join_wsn(&mut self, files: &crate::wsn::Files, id: u32) -> Result<bool, String> {
        if !self.can_join(id) {
            return Ok(false);
        }
        let Some(companion) = wsn_content::load_companion(files, id)? else {
            return Ok(false);
        };
        self.0.retain(|cast| cast.id != id);
        self.0.push(companion);
        Ok(true)
    }

    fn can_join(&self, id: u32) -> bool {
        self.get(id).is_none()
            && self
                .0
                .iter()
                .filter(|cast| !cast.state.status.vanished)
                .count()
                < 6
    }

    pub(super) fn change_in_format(
        &mut self,
        directory: &Path,
        cast_id: u32,
        join: bool,
        classic: bool,
    ) -> Result<(), String> {
        if !join {
            self.0.retain(|companion| companion.id != cast_id);
        } else if self.can_join(cast_id) {
            self.0.retain(|companion| companion.id != cast_id);
            let cast = if classic {
                find_wid_optional(directory, cast_id, 2)?
                    .map(|wid| {
                        let (profile, state) = read_cast(&mut &wid.bytes[wid.offset..])
                            .map_err(|error| at(&wid.path, error))?;
                        Ok::<_, String>((wid.name, profile, state))
                    })
                    .transpose()?
            } else {
                super::find_wid_optional(directory, cast_id, Header::Cast)?
                    .map(|wid| {
                        let (profile, state) = read_next_cast_state(&wid.bytes[wid.offset..])
                            .map_err(|error| at(&wid.path, error))?;
                        Ok::<_, String>((wid.name, profile, state))
                    })
                    .transpose()?
            };
            if let Some((name, profile, state)) = cast {
                self.0.push(Companion {
                    id: cast_id,
                    name,
                    profile,
                    state,
                });
            }
        }
        Ok(())
    }
}
