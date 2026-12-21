//! State that `native_identity` owns.

pub const FRESH_SCENARIO_NATIVE_ID_SEED: u32 = 1_000_000;

pub const MAP_READ_NATIVE_ID_RESERVATION: u32 = 0x2710;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum NativeFreshIdPhase {
    // Preserve these existing derived-Hash discriminants when adding phases.
    PrefixSaved,
    MapReadReserved,
    BuildingPrefix,
    #[cfg(feature = "region-authority")]
    Federation(NativeNumericGrant),
}

/// Exclusive positive i32 interval (start, end]. Gaps are retired, not reused.
/// This is a fiscal range for native constructors, not a stable object ID.
#[cfg(feature = "region-authority")]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct NativeNumericGrant {
    pub session: u64,
    pub lane: u16,
    pub sequence: u64,
    pub start: u32,
    pub end: u32,
}

#[cfg(feature = "region-authority")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NativeNumericReceipt {
    pub grant: NativeNumericGrant,
    pub consumed_through: u32,
}

#[cfg(feature = "region-authority")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NativeNumericBootstrap {
    pub session: u64,
    pub lanes: u16,
    pub saved_prefix: u32,
    pub reserved_through: u32,
}

#[cfg(feature = "region-authority")]
impl NativeNumericBootstrap {
    pub fn fence(self, lane: u16) -> NativeNumericGrant {
        NativeNumericGrant { session: self.session, lane, sequence: 0,
            start: self.reserved_through, end: self.reserved_through }
    }
    pub fn validate(self) -> Result<(), &'static str> {
        if self.session == 0 || !(1..=1024).contains(&self.lanes)
            || self.saved_prefix > self.reserved_through
            || self.reserved_through >= i32::MAX as u32
        { return Err("invalid native numeric bootstrap fence"); }
        Ok(())
    }
}

/// One Scenario's wrapping numeric-ID cursor. Original689310/689470 save/load
/// +214 as part of the raw Scenario block;683560 preserves it while resetting
/// the adjacent RNG. Evidence: tools/spatial_oracle/native_id_snapshot.
#[derive(Clone, Debug, Hash, serde::Serialize, serde::Deserialize)]
pub struct NativeUniqueIdCursor {
    value: u32,
    saved_after_fresh_prefix: u32,
    phase: NativeFreshIdPhase,
}

impl NativeUniqueIdCursor {
    /// Campaign Full_Init686B20 runs optional named-INI Process and final
    /// root/LANG/map Process before its one actual House generation. Reset
    /// destroys registries without rewinding Scenario+214. Subsequent House,
    /// Super and Resize constructors use this same cursor before it is saved.
    pub fn begin_campaign_prefix(early_type_count: usize, rebuilt_type_count: usize) -> Self {
        let value = advance(
            advance(FRESH_SCENARIO_NATIVE_ID_SEED, early_type_count),
            rebuilt_type_count,
        );
        Self {
            value,
            saved_after_fresh_prefix: FRESH_SCENARIO_NATIVE_ID_SEED,
            phase: NativeFreshIdPhase::BuildingPrefix,
        }
    }

    /// The campaign's one MapClass::Resize565C10 follows House Read_INI.
    /// InitializeScenarioFromINI's call at `0x006874E2` goes through
    /// `RadarClass::CreateEmptyMap @ 0x00653F50`, which only forwards to it.
    /// Fill consumes no native IDs; mapreader4AD026 then saves this checkpoint
    /// before theater construction and the saved+0x2710 overwrite.
    pub fn finish_campaign_prefix_after_resize(
        &mut self,
        map_width: u32,
        map_height: u32,
    ) -> Result<(), NativeIdentityError> {
        if self.phase != NativeFreshIdPhase::BuildingPrefix {
            return Err(NativeIdentityError::FreshPrefixAlreadyFinished);
        }
        self.value = self
            .value
            .wrapping_add(resize_constructor_count(map_width, map_height));
        self.saved_after_fresh_prefix = self.value;
        self.phase = NativeFreshIdPhase::PrefixSaved;
        Ok(())
    }

    /// The explicit test/dev simulation entry starts with this declared cursor.
    /// Production descriptors install their original Full_Init prefix instead.
    pub fn for_synthetic_simulation() -> Self {
        Self {
            value: 0,
            saved_after_fresh_prefix: 0,
            phase: NativeFreshIdPhase::MapReadReserved,
        }
    }

    /// Original410230's no-Scenario branch stores zero, but admitted gameplay
    /// always owns a Scenario. A missing production prefix is an initialization
    /// defect, not permission to silently use that unrelated native branch.
    pub fn assign_runtime(cursor: &mut Option<Self>) -> i32 {
        cursor
            .as_mut()
            .expect("runtime constructor requires the admitted Scenario native-ID cursor")
            .next_id()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn test_at_current_value(value: u32) -> Self {
        Self {
            value,
            saved_after_fresh_prefix: value.wrapping_sub(MAP_READ_NATIVE_ID_RESERVATION),
            phase: NativeFreshIdPhase::MapReadReserved,
        }
    }

    pub fn from_saved_prefix(saved_after_fresh_prefix: u32) -> Self {
        Self {
            value: saved_after_fresh_prefix,
            saved_after_fresh_prefix,
            phase: NativeFreshIdPhase::PrefixSaved,
        }
    }

    /// Assign the next native ID. Addition deliberately wraps and the returned
    /// i32 preserves the resulting bit pattern.
    pub fn next_id(&mut self) -> i32 {
        #[cfg(feature = "region-authority")]
        if let NativeFreshIdPhase::Federation(grant) = self.phase {
            // Existing constructors are infallible and may already have side
            // effects. An exhausted lease is a fatal authority session error,
            // NEVER a wrapping ID, retry of a half-turn, or silent fallback.
            assert!(self.value < grant.end, "native numeric grant exhausted; abort authority session");
            self.value += 1;
            return self.value as i32;
        }
        self.value = self.value.wrapping_add(1);
        self.value as i32
    }

    #[cfg(feature = "region-authority")]
    pub fn seal_federation_bootstrap(&mut self, session: u64, lanes: u16)
        -> Result<NativeNumericBootstrap, &'static str>
    {
        if self.phase != NativeFreshIdPhase::MapReadReserved {
            return Err("numeric bootstrap requires completed stock map read");
        }
        let boot = NativeNumericBootstrap { session, lanes,
            saved_prefix: self.saved_after_fresh_prefix, reserved_through: self.value };
        boot.validate()?;
        self.phase = NativeFreshIdPhase::Federation(boot.fence(0));
        Ok(boot)
    }

    #[cfg(feature = "region-authority")]
    pub fn federation_receiver(boot: NativeNumericBootstrap, lane: u16)
        -> Result<Self, &'static str>
    {
        boot.validate()?;
        if lane == 0 || lane >= boot.lanes { return Err("invalid receiver lane"); }
        Ok(Self { value: boot.reserved_through, saved_after_fresh_prefix: boot.saved_prefix,
            phase: NativeFreshIdPhase::Federation(boot.fence(lane)) })
    }

    #[cfg(feature = "region-authority")]
    pub fn federation_receipt(&self) -> Option<NativeNumericReceipt> {
        match self.phase {
            NativeFreshIdPhase::Federation(grant) => Some(NativeNumericReceipt {
                grant, consumed_through: self.value,
            }),
            _ => None,
        }
    }

    #[cfg(feature = "region-authority")]
    pub fn validate_federation_grant(&self, expected: NativeNumericReceipt, next: NativeNumericGrant)
        -> Result<(), &'static str>
    {
        if self.federation_receipt() != Some(expected) { return Err("stale numeric receipt"); }
        let old = expected.grant;
        if next.session != old.session || next.lane != old.lane
            || old.sequence.checked_add(1) != Some(next.sequence)
            || next.start < old.end || next.end <= next.start || next.end > i32::MAX as u32
        { return Err("invalid native numeric grant"); }
        Ok(())
    }

    #[cfg(feature = "region-authority")]
    pub fn admit_federation_grant(&mut self, expected: NativeNumericReceipt, next: NativeNumericGrant)
        -> Result<(), &'static str>
    {
        self.validate_federation_grant(expected, next)?;
        self.value = next.start;
        self.phase = NativeFreshIdPhase::Federation(next);
        Ok(())
    }

    /// Enter the map reader by setting from the saved Full_Init snapshot.
    ///
    /// Shadowed theater constructors may have advanced the current cursor in
    /// between; native overwrites that current value with `C_saved + 0x2710`.
    pub fn reserve_map_read_from_saved(&mut self) -> Result<u32, NativeIdentityError> {
        if self.phase == NativeFreshIdPhase::BuildingPrefix {
            return Err(NativeIdentityError::FreshPrefixNotFinished);
        }
        if self.phase != NativeFreshIdPhase::PrefixSaved {
            return Err(NativeIdentityError::MapReadReservationAlreadyApplied);
        }
        self.value = self
            .saved_after_fresh_prefix
            .wrapping_add(MAP_READ_NATIVE_ID_RESERVATION);
        self.phase = NativeFreshIdPhase::MapReadReserved;
        Ok(self.value)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn current_raw(&self) -> u32 {
        self.value
    }

    /// Scenario+214, the next native unique id this cursor hands out.
    pub fn value(&self) -> u32 {
        self.value
    }

    /// Where the fresh-id prefix stands (`NativeFreshIdPhase`).
    pub fn phase(&self) -> NativeFreshIdPhase {
        self.phase
    }

    pub fn saved_after_fresh_prefix(&self) -> u32 {
        self.saved_after_fresh_prefix
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum NativeIdentityError {
    #[error("accepted native-ID prefix must be installed before map and House construction")]
    AcceptedPrefixRequiresPreMapWorld,
    #[error("fresh native-ID prefix has not reached its saved Resize checkpoint")]
    FreshPrefixNotFinished,
    #[error("fresh native-ID prefix was already finished")]
    FreshPrefixAlreadyFinished,
    #[error("fresh native-ID map-read reservation was already applied")]
    MapReadReservationAlreadyApplied,
}

pub fn resize_constructor_count(map_width: u32, map_height: u32) -> u32 {
    map_height
        .wrapping_mul(map_width.wrapping_mul(2).wrapping_sub(1))
        .wrapping_add(1)
}

pub fn advance(value: u32, count: usize) -> u32 {
    value.wrapping_add(count as u32)
}

#[cfg(all(test, feature = "region-authority"))]
mod numeric_grant_tests {
    use super::*;
    #[test]
    fn grant_fences_stock_wrap_stale_receipts_and_exhaustion() {
        let mut stock=NativeUniqueIdCursor::test_at_current_value(u32::MAX);
        assert_eq!(stock.next_id(),0); // ordinary constructor remains wrapping
        let mut a=NativeUniqueIdCursor::test_at_current_value(20_000);
        let boot=a.seal_federation_bootstrap(9,2).unwrap();
        let mut b=NativeUniqueIdCursor::federation_receiver(boot,1).unwrap();
        let old=a.federation_receipt().unwrap();
        let grant=NativeNumericGrant {session:9,lane:0,sequence:1,start:20_000,end:20_002};
        a.admit_federation_grant(old,grant).unwrap();
        assert_eq!(a.next_id(),20_001);
        let second=NativeNumericGrant {session:9,lane:1,sequence:1,start:20_002,end:20_003};
        b.admit_federation_grant(b.federation_receipt().unwrap(),second).unwrap();
        assert_eq!(b.next_id(),20_003);
        assert!(a.admit_federation_grant(old,grant).is_err());
        assert_eq!(a.next_id(),20_002);
        let exhausted=std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| a.next_id()));
        assert!(exhausted.is_err());
        assert_eq!(a.value(),20_002);
        let invalid=NativeNumericGrant {session:9,lane:0,sequence:2,start:i32::MAX as u32,end:i32::MAX as u32+1};
        assert!(a.admit_federation_grant(a.federation_receipt().unwrap(),invalid).is_err());
    }
}
