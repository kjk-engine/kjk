//! The engine routines scripts call (`Engine`, a `Host` for the VM): the
//! bound ones over the step's `View` and the scripts' `State`; every other
//! one a counted gap.

use crate::math::DetFloat as _;
use std::cmp::Ordering;
use std::sync::Arc;

use script_ncs::catalog::Routine;
use script_ncs::vm::{self, Deferred, Handle, Host, ObjectId, Value};

use super::actions::{Action, Target, Use};
use super::effects::{self, Applied, Effect, Hold};
use super::items;
use super::maths::Maths;
use super::party;
use super::shapes::Shape;
use super::state::{SPELL_EVENT, global, set_global};
use super::{
    AREA, CastDelivery, Change, Character, Criterion, Event, HUNDREDTHS, Hook, Library, MODULE,
    MOST_NESTED, Out, Pending, Report, State, Thing, View, finish, flat, key, name, nearest_first,
    nth_nearest, perception, resref, tagged, twice_average,
};
use crate::combat::effects::{ALL_SAVES, Lasting, Modifies, POISON_ID, Subtype, state};
use crate::combat::sheet::{Feats, Powers, flags};
use crate::inventory;
use crate::module::{Global, ModuleData, ObjectKind};
use crate::notice::{Notice, Screen};
use crate::rng::SimRng;
use crate::snapshot::{Departure, Going, StatusKind};

/// The routines bound, each by its `nwscript.nss` name; `Bound::named`
/// maps a name to its binding.
macro_rules! bound {
    ($($routine:ident),* $(,)?) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub(super) enum Bound {
            $($routine,)*
            /// `d2` to `d100`: so many sides.
            Dice(u32),
            Abs,
            Fabs,
            /// `PrintString`, `AurPostString`: traced.
            Print,
            /// `cos`, `sin`, `pow` and the rest (`script::maths`).
            Maths(Maths),
        }

        impl Bound {
            pub(super) fn named(name: &str) -> Option<Bound> {
                Some(match name {
                    $(stringify!($routine) => Bound::$routine,)*
                    "d2" => Bound::Dice(2),
                    "d3" => Bound::Dice(3),
                    "d4" => Bound::Dice(4),
                    "d6" => Bound::Dice(6),
                    "d8" => Bound::Dice(8),
                    "d10" => Bound::Dice(10),
                    "d12" => Bound::Dice(12),
                    "d20" => Bound::Dice(20),
                    "d100" => Bound::Dice(100),
                    "abs" => Bound::Abs,
                    "fabs" => Bound::Fabs,
                    "PrintString" | "AurPostString" => Bound::Print,
                    _ => return Maths::named(name).map(Bound::Maths),
                })
            }
        }
    };
}

bound! {
    GetGlobalNumber, SetGlobalNumber, GetGlobalBoolean, SetGlobalBoolean, GetGlobalLocation,
    SetGlobalLocation,
    GetGlobalString, SetGlobalString, GetLocalBoolean, SetLocalBoolean,
    GetLocalNumber, SetLocalNumber,
    GetObjectByTag, GetWaypointByTag, GetNearestObjectByTag, GetTag,
    GetIsObjectValid, GetFirstPC, GetPartyMemberByIndex, GetIsPC, GetModule,
    GetArea, GetObjectType, GetIsDead, GetIsOpen, GetLocked, SetLocked,
    GetPosition, GetFacing, GetLocation, Location, GetPositionFromLocation,
    GetFacingFromLocation, GetDistanceBetween, GetDistanceToObject,
    GetDistanceBetween2D, GetDistanceToObject2D, GetDistanceBetweenLocations,
    GetDistanceBetweenLocations2D,
    GetCurrentHitPoints, GetMaxHitPoints,
    GetEnteringObject, GetExitingObject, GetModuleItemAcquired, GetModuleItemLost, GetClickingObject,
    GetLastOpenedBy,
    GetLastUsedBy, GetLastClosedBy,
    GetLastDisturbed,
    GetLastKiller, GetLastDamager, GetRunScriptVar, GetUserDefinedEventNumber,
    GetLastPerceived, GetLastPerceptionSeen, GetLastPerceptionVanished,
    GetLastPerceptionHeard, GetLastPerceptionInaudible, GetObjectSeen, GetObjectHeard,
    GetAttackTarget, GetAttemptedAttackTarget, GetNearestCreature, GetIsEnemy, GetIsFriend,
    GetIsNeutral, GetStandardFaction, GetRacialType, GetHitDice, GetHasSpell,
    IsObjectPartyMember, FindSubString, ActionAttack, GetIsInCombat, GetLastAttacker,
    TalentSpell, TalentFeat, TalentSkill, GetIsTalentValid, GetTypeFromTalent, GetIdFromTalent,
    GetCategoryFromTalent, GetCreatureHasTalent, GetCreatureTalentBest, GetCreatureTalentRandom,
    ActionUseTalentOnObject, ActionUseTalentAtLocation, GetLastHostileTarget, GetIsDebilitated,
    GetLevelByClass, GetClassByPosition, GetLastSpellCaster, GetLastSpell, GetLastSpellHarmful,
    EffectDamage, EffectHeal, EffectDeath, EffectHealForcePoints, EffectDamageForcePoints,
    EffectLinkEffects, SetEffectIcon, ApplyEffectToObject, ApplyEffectAtLocation, CutsceneAttack,
    SetListening, GetIsListening, SetListenPattern, GetListenPatternNumber, GetLastSpeaker,
    SpeakString, ActionSpeakString, GetSubRace, GetGender, GetIsEncounterCreature,
    GetAttemptedSpellTarget, GetAttemptedMovementTarget, GetFirstObjectInArea,
    GetNextObjectInArea, GetFirstInPersistentObject, GetNextInPersistentObject,
    GetFirstObjectInShape, GetNextObjectInShape, GetNearestObject, ActionRandomWalk, ShipBuild,
    EffectAbilityIncrease, EffectAbilityDecrease, EffectACIncrease, EffectACDecrease,
    EffectSavingThrowIncrease, EffectSavingThrowDecrease, EffectAttackIncrease,
    EffectAttackDecrease, EffectDamageIncrease, EffectDamageDecrease, EffectDamageResistance,
    EffectDamageImmunityIncrease, EffectDamageImmunityDecrease, EffectImmunity,
    EffectMovementSpeedIncrease, EffectMovementSpeedDecrease, EffectModifyAttacks,
    EffectTemporaryForcePoints, EffectTemporaryHitpoints, EffectForceShield, EffectResurrection,
    EffectEntangle, EffectPoison,
    EffectSkillIncrease, EffectSkillDecrease, EffectAssuredHit, EffectForceResistanceIncrease,
    EffectStunned, EffectParalyze, EffectHorrified, EffectDroidStun, EffectChoke, EffectSleep,
    EffectWhirlWind, EffectDisguise, EffectVisualEffect, EffectBeam, EffectAssuredDeflection, EffectForceJump, GetFirstEffect, GetNextEffect,
    GetIsEffectValid, GetEffectType, GetEffectCreator, GetEffectSpellId, RemoveEffect, RemoveEffectByID,
    ClearAllEffects, GetHasSpellEffect, GetSpellId, GetSpellTargetObject,
    GetSpellTargetLocation, GetSpellSaveDC, GetCasterLevel, ResistForce, WillSave, FortitudeSave,
    ReflexSave, GetAbilityScore, GetAbilityModifier, GetIsLinkImmune, EventSpellCastAt, EffectForceFizzle,
    EffectForceResisted, EffectForcePushed, EffectForcePushTargeted, EffectLightsaberThrow,
    SoundObjectPlay, SoundObjectStop, SoundObjectFadeAndStop, SoundObjectSetVolume,
    SoundObjectSetFixedVariance,
    SoundObjectGetVolume, MusicBackgroundPlay, MusicBackgroundStop, MusicBackgroundChangeDay,
    MusicBackgroundChangeNight, MusicBackgroundGetDayTrack, MusicBackgroundGetNightTrack,
    MusicBattlePlay, MusicBattleStop, MusicBattleChange, MusicBackgroundGetBattleTrack,
    AmbientSoundPlay, AmbientSoundStop, AmbientSoundChangeDay, AmbientSoundChangeNight,
    AmbientSoundSetDayVolume, AmbientSoundSetNightVolume,
    GetLoadFromSaveGame,
    CreateItemOnObject, CreateItemOnFloor, GetItemInSlot, GetFirstItemInInventory,
    GetNextItemInInventory, GetItemPossessedBy, GetItemPossessor, GetBaseItemType, GetWeaponRanged,
    GetItemStackSize, GetNumStackedItems, SetItemStackSize, GetItemHasItemProperty,
    GetItemCharges, SetItemCharges, DestroyObject, ActionEquipItem, ActionUnequipItem,
    ActionGiveItem, ActionTakeItem, GetGold, GiveGoldToCreature, TakeGoldFromCreature,
    GetPlotFlag, SetPlotFlag, GetIdentified, SetIdentified, SetItemNonEquippable,
    AddAvailableNPCByObject, AddAvailableNPCByTemplate, RemoveAvailableNPC, IsAvailableCreature,
    AddPartyMember, RemovePartyMember, IsNPCPartyMember, GetPartyMemberCount, SetPartyLeader,
    GetNPCAIStyle, SetNPCAIStyle, GetPartyAIStyle, SetPartyAIStyle, GetSoloMode, SetSoloMode,
    GetPlayerRestrictMode, SetPlayerRestrictMode, GetNPCSelectability, SetNPCSelectability,
    SpawnAvailableNPC, SaveNPCState, SwitchPlayerCharacter, CreateObject,
    DelayCommand, AssignCommand, ExecuteScript, SignalEvent, EventUserDefined,
    ActionDoCommand, ActionWait, ActionMoveToObject, ActionMoveToLocation,
    ActionForceMoveToObject, ActionForceMoveToLocation, ActionJumpToObject,
    ActionJumpToLocation, JumpToObject, JumpToLocation, ActionOpenDoor,
    ActionCloseDoor, YavinHackCloseDoor, ActionUseObject, ActionInteractObject, ActionPlayAnimation, ActionStartConversation, BeginConversation,
    SpeakOneLinerConversation, BarkString, GetIsInConversation, GetIsConversationActive,
    GetPCSpeaker, ActionPauseConversation, ActionResumeConversation, SetCustomToken,
    SetDialogPlaceableCamera, SetLockOrientationInDialog, SetLockHeadFollowInDialog,
    GetScriptParameter, GetScriptStringParameter,
    ClearAllActions, GetCurrentAction, SetCommandable, GetCommandable,
    SetFacing, SetFacingPoint,
    Random, IntToString, FloatToString, IntToFloat, FloatToInt, StringToInt,
    GetStringLength, GetSubString, GetStringLeft, GetStringRight,
    GetModuleName, GetTimeHour, GetTimeMinute, GetTimeSecond, GetTimeMillisecond, EndGame,
    StartCreditSequence, IsCreditSequenceInProgress, PlayRoomAnimation,
    GetObjectPersonalSpace, IncrementGlobalNumber, DecrementGlobalNumber,
    RemoveHeartbeat, GetStringByStrRef, GetLastHostileActor, GetHasFeat, GetFeatAcquired,
    GrantFeat, GetHasSkill,
    GetSkillRank,
    GetIsPartyLeader, GetPartyLeader, GetIsPlayerMadeCharacter, GetNextPC, GetUserActionsPending,
    ObjectToString, PlayAnimation, GetLevelByPosition, Vector, VectorNormalize, VectorMagnitude,
    SetHealTarget, GetHealTarget, GetCurrentForcePoints, GetMaxForcePoints, GiveItem,
    GetSpellForcePointCost, ChangeToStandardFaction, ChangeFactionByFaction, CancelCombat, SetLightsaberPowered, SurrenderToEnemies, SurrenderRetainBuffs, SurrenderByFaction, SetMinOneHP, GetMinOneHP,
    GetGoodEvilValue, GetAlignmentGoodEvil, AdjustAlignment, SetGoodEvilValue,
    GetName, GetReputation, AdjustReputation, SetIsDestroyable, GetFactionEqual,
    GetFactionAverageReputation, GetModuleFileName, GetIsLiveContentAvailable, GetIsXBox,
    PlayRumblePattern, StopRumblePattern, SetForceAlwaysUpdate, SetCreatureAILevel,
    ResetCreatureAILevel, EnableRendering, HasLineOfSight, GetRandomDestination,
    SetOrientOnClick, DisableHealthRegen, IsMeditating, GetInfluence, SetInfluence, ModifyInfluence,
    AddAvailablePUPByTemplate, AddAvailablePUPByObject, AssignPUP, SpawnAvailablePUP,
    AddPartyPuppet, GetPUPOwner, GetIsPuppet, SavePUPByObject, ActionFollowOwner,
    RemoveNPCFromPartyToBase, RebuildPartyTable, SaveNPCByObject, SetForfeitConditions,
    GetLastForfeitViolation,
    GetAreaUnescapable,
    SetAreaUnescapable, SetMaxHitPoints, GetIsPoisoned,
    SendMessageToPC, OpenStore, ShowUpgradeScreen, ShowChemicalUpgradeScreen, ShowLevelUpGUI, ShowPartySelectionGUI,
    PopUpDeathGUIPanel, DisplayMessageBox, PlayMovie, SetGlobalFadeOut, SetGlobalFadeIn,
    HoldWorldFadeInForDialog, SetFadeUntilScript, EnableVideoEffect, DisableVideoEffect,
    StartNewModule, ShowGalaxyMap,
    SetPlanetSelectable, GetPlanetSelectable, SetPlanetAvailable, GetPlanetAvailable, ResetDialogState,
    GetSelectedPlanet, PlayPazaak, GetLastPazaakResult,
    AddJournalQuestEntry, RemoveJournalQuestEntry, GetJournalEntry, GetJournalQuestExperience,
    GiveXPToCreature, SetXP, GetXP, GivePlotXP, AddMultiClass,
    GetLockKeyRequired, GetLockLockable, GetLockUnlockDC, GetLockLockDC, GetLastUnlocked,
    GetLastLocked, ActionUnlockObject, ActionLockObject, GetIsDoorActionPossible, DoDoorAction,
    GetLastAttackAction, GetLastAttackResult, GetWasForcePowerSuccessful, GetAppearanceType,
    GetCreatureSize, GetCreatureMovmentType, GetLastForcePowerUsed, GetLastCombatFeatUsed, GetTotalDamageDealt,
    GetSpellTarget, ActionMoveAwayFromObject, ActionFollowLeader, ActionEquipMostDamagingMelee,
    ActionEquipMostDamagingRanged, ActionSwitchWeapons, PlaySound, SetMapPinEnabled,
    ExploreAreaForPlayer, RevealMap,
    GetReflexAdjustedDamage,
    GetIsTrapped, GetTrapBaseType, GetTrapDetectable, GetTrapDisarmable, GetTrapFlagged,
    GetTrapOneShot, GetTrapDetectDC, GetTrapDisarmDC, GetTrapKeyTag, GetTrapCreator,
    GetTrapDetectedBy, SetTrapDetectedBy, SetTrapDisabled, GetLastTrapDetected, GetLastDisarmed,
    GetNearestTrapToObject, VersusTrapEffect, AwardStealthXP, GetStealthXPEnabled,
    SetStealthXPEnabled, GetCurrentStealthXP, SetCurrentStealthXP, GetMaxStealthXP,
    SetMaxStealthXP, GetStealthXPDecrement, SetStealthXPDecrement, IsStealthed,
    EffectCutSceneParalyze, EffectCutSceneStunned, EffectCutSceneHorrified, EffectCrush,
    EffectDroidConfused, EffectMindTrick, EffectDroidScramble, EffectBlind, EffectTrueSeeing,
    EffectFury, EffectForceSight, EffectForceBody, EffectBodyFuel, EffectPsychicStatic,
    EffectFactionModifier, EffectVPRegenModifier, EffectFPRegenModifier, EffectRegenerate,
    RemoveEffectByExactMatch, GetIsImmune, FaceObjectAwayFromObject, ActionCastFakeSpellAtObject,
    ActionCastFakeSpellAtLocation, ActionCastSpellAtObject, ActionCastSpellAtLocation,
    ActionUseSkill, ActionSurrenderToEnemies, GetLastWeaponUsed, GetFoundEnemyCreature,
    GetBlockingCreature, GetBlockingDoor, GetInventoryDisturbItem,
    // TSL's combat and Force (`script::force`).
    GetSpellBaseForcePointCost, GetSpellFormMask, GetSpellAcquired, GrantSpell, IsFormActive,
    SetCurrentForm, IsInTotalDefense, AddBonusForcePoints, SetBonusForcePoints,
    GetBonusForcePoints, AdjustCreatureAttributes, AdjustCreatureSkills,
    ModifyFortitudeSavingThrowBase, ModifyReflexSavingThrowBase, ModifyWillSavingThrowBase,
    GetSkillRankBase, GetRacialSubType, IsRunning, GetCombatActionsPending, SetFakeCombatState,
    CreatureFlourishWeapon, ForceHeartbeat, GetOwnerDemolitionsSkill, SpawnMine, DetonateMine,
    RoundsToSeconds, HoursToSeconds, TurnsToSeconds, AngleToVector, VectorToAngle, GetGameDifficulty,
    IsMoviePlaying, QueueMovie, PlayMovieQueue, SetInputClass, UnlockAllSongs, PauseGame,
    EnableRain, ShowDemoScreen, YavinHackDoorClose, SoundObjectGetPitchVariance,
    SoundObjectSetPosition, NoClicksFor, ActionBarkString, SetKeepStealthInDialog,
    DisplayFeedBackText, ShowTutorialWindow, DisableMap, SetDisableTransit, SetReturnStrref,
    ChangeObjectAppearance, DuplicateHeadAppearance, PlayOverlayAnimation, DisplayDatapad,
    GetEncounterActive, SetEncounterActive, GetEncounterSpawnsMax, SetEncounterSpawnsMax,
    GetEncounterSpawnsCurrent, SetEncounterSpawnsCurrent, SetEncounterDifficulty,
    GetEncounterDifficulty, CancelPostDialogCharacterSwitch,
    // Strings, as the executables' `CExoString` works them.
    GetStringUpperCase, GetStringLowerCase, InsertString, StringToFloat, IntToHexString,
    // Factions and the sheet, as override mods ask them.
    GetFirstFactionMember, GetNextFactionMember, ChangeFaction, GetFactionLeader, GetAC,
    GetFortitudeSavingThrow, GetReflexSavingThrow, GetWillSavingThrow, GetChallengeRating,
    GetGoldPieceValue, FloatingTextStrRefOnCreature, FloatingTextStringOnCreature,
    ActionUseFeat, ActionEquipMostEffectiveArmor,
    // Effects, as the executables build them.
    EffectHaste, EffectConcealment, EffectMissChance, EffectSpellImmunity, EffectKnockdown,
    EffectForceDrain,
    // TSLRCM's, and the actions on items lying about.
    ActionForceFollowObject, DoSinglePlayerAutoSave, GetLastPlayerDied, ShowSwoopUpgradeScreen,
    ActionPickUpItem, ActionPutDownItem, EffectInvisibility, EffectDamageReduction,
    EffectDamageShield,
    // K1's own scripts' last (`script::rare`).
    GetHasInventory, GetInventoryDisturbType, GetItemActivated, GetItemActivator, ChangeItemCost,
    AddToParty, RemoveFromParty, SetAvailableNPCId, PlayVisualAreaEffect,
    EffectBlasterDeflectionIncrease, EffectBlasterDeflectionDecrease, GetDamageDealtByType,
    GetMetaMagicFeat, GetSubScreenID, SetButtonMashCheck, GetButtonMashCheck, SetMusicVolume,
    GetCheatCode,
    // What a Force power's impact script may call (mods' scripts call these).
    EffectConfused, EffectFrightened, EffectForceResistanceDecrease, EffectSeeInvisible,
    MagicalEffect, SupernaturalEffect, ExtraordinaryEffect, VersusAlignmentEffect,
    VersusRacialTypeEffect, GetEffectSubType, GetEffectDurationType, GetHasFeatEffect,
    GetAreaOfEffectCreator, TouchAttackMelee, TouchAttackRanged, SetForcePowerUnsuccessful,
    GetSpellCastItem,
}

/// Whether the routine `name` (`nwscript.nss`) is bound: in the table here,
/// or a minigame's that `script::minigame` answers on a course (it reaches
/// those by name first). Every other one is a counted gap (`kjk script
/// check` lists those the scripts call).
pub fn bound(name: &str) -> bool {
    Bound::named(name).is_some() || super::minigame::handles(name)
}

/// TSL's game key (`ModuleData::game`), for its executable's own rules.
pub(super) const TSL: &str = "tsl";

/// K1's Yavin Station: its live content package (`LIVE_CONTENT_PKG1`).
const LIVE_YAVIN: i32 = 1;

/// `EffectInvisibility`'s types (`INVISIBILITY_TYPE_…`).
const INVISIBILITY_TYPES: [&str; 3] = [
    "INVISIBILITY_TYPE_NORMAL",
    "INVISIBILITY_TYPE_DARKNESS",
    "INVISIBILITY_TYPE_IMPROVED",
];

/// The Remote's tag (TSL's puppet 0, `RebuildPartyTable`).
const REMOTE: &str = "remote";

/// The player's own character as the party routines name it
/// (`SwitchPlayerCharacter`'s switch back).
const NPC_PLAYER: i32 = -1;

/// Who did what last to an object (`State::last`), for `GetLast…`; what
/// it last perceived, and how (a `perception` kind).
pub mod last {
    pub const OPENED: u8 = 0;
    pub const USED: u8 = 1;
    pub const DAMAGER: u8 = 2;
    pub const KILLER: u8 = 3;
    pub const PERCEIVED: u8 = 4;
    pub const PERCEPTION: u8 = 5;
    pub const ATTACKER: u8 = 6;
    pub const SPELL_CASTER: u8 = 7;
    pub const SPELL: u8 = 8;
    pub const SPELL_HARMFUL: u8 = 9;
    pub const SPEAKER: u8 = 10;
    pub const CLOSED: u8 = 11;
    pub const DISTURBED: u8 = 12;
    /// The last to attack it or cast a harmful power at it
    /// (`GetLastHostileActor`), cleared once it is out of combat.
    pub const HOSTILE: u8 = 13;
    /// Whom a healer means to heal (`SetHealTarget`, `GetHealTarget`).
    pub const HEAL_TARGET: u8 = 14;
    pub const UNLOCKED: u8 = 15;
    pub const LOCKED: u8 = 16;
    /// What its last attack was (`GetLastAttackAction`): `ATTACK_OBJECT`
    /// (a blow, with a combat feat or not) or `ATTACK_POWER`; the Force
    /// power and the combat feat it last used (rows).
    pub const ATTACK_ACTION: u8 = 17;
    pub const FORCE_POWER: u8 = 18;
    pub const COMBAT_FEAT: u8 = 19;
    /// The hit points its last damage took (`GetTotalDamageDealt`).
    pub const DAMAGE: u8 = 20;
    /// Whom its last Force power reached (`GetSpellTarget`).
    pub const SPELL_TARGET: u8 = 21;

    pub const ATTACK_OBJECT: u32 = 0;
    pub const ATTACK_POWER: u32 = 1;
    /// How its last blow came out (`GetLastAttackResult`): a
    /// `combat::Outcome` (hit, critical, assured, parried, deflected,
    /// refused).
    pub const ATTACK_RESULT: u8 = 23;
    /// Whether its last Force power's impact landed (1) or not (0):
    /// `GetWasForcePowerSuccessful`.
    pub const POWER_LANDED: u8 = 24;
    /// The last to disarm a trap (`GetLastDisarmed`).
    pub const DISARMED: u8 = 25;
    /// The last trap a creature detected (`GetLastTrapDetected`).
    pub const TRAP_DETECTED: u8 = 26;
    /// The item its last attack that reached its target struck with
    /// (`GetLastWeaponUsed`).
    pub const WEAPON: u8 = 27;
    /// The door that last blocked its way (`GetBlockingDoor`), the creature
    /// it last went round and a hostile it met doing so
    /// (`GetBlockingCreature`, `GetFoundEnemyCreature`).
    pub const BLOCKING_DOOR: u8 = 28;
    pub const BLOCKING_CREATURE: u8 = 29;
    pub const FOUND_ENEMY: u8 = 30;
    /// The item its inventory was last disturbed with
    /// (`GetInventoryDisturbItem`).
    pub const DISTURB_ITEM: u8 = 31;
    /// The number of the listen pattern its last dialogue event matched
    /// (`GetListenPatternNumber`, as an `i32`'s bits): −1 for a click.
    pub const PATTERN: u8 = 32;
    /// The module's: the player whose death ran its `Mod_OnPlrDeath`
    /// (`GetLastPlayerDied`).
    pub const PLAYER_DIED: u8 = 33;
    /// How its inventory was last disturbed (`GetInventoryDisturbType`):
    /// `INVENTORY_DISTURB_TYPE_ADDED` (0) or `REMOVED` (1).
    pub const DISTURB_TYPE: u8 = 34;
    /// Its last damage's types (`DAMAGE_TYPE_*` bits) and what it took in
    /// whole points after its resistances (`GetDamageDealtByType`).
    pub const DAMAGE_TYPES: u8 = 35;
    pub const DAMAGE_DEALT: u8 = 36;
    /// Its last cast's metamagic (`GetMetaMagicFeat`).
    pub const METAMAGIC: u8 = 37;
    /// Set (1) while its rounds are a scene's: its last attack was a
    /// script's `CutsceneAttack`, and no attack or talent of its own has
    /// begun since. Such a round ends with no `OnEndCombatRound`
    /// (`world::scripts::rounds`).
    pub const SCENE_ROUND: u8 = 38;
    /// The last object to enter, exit, or click this object (`GetEnteringObject`,
    /// `GetExitingObject`, `GetClickingObject`), persisted across `DelayCommand`
    /// and `ExecuteScript` chains just as the original engine does.
    pub const ENTERED: u8 = 39;
    pub const EXITED: u8 = 40;
    pub const CLICKED: u8 = 41;
}

/// The listen pattern number `who`'s last dialogue event matched, kept on
/// it (`last::PATTERN`) so its other scripts read it too: K1's
/// `k_ai_master` hands a click on one whose spawn asked for it to its
/// `OnUserDefined` (event 1004), which begins the conversation only for
/// pattern −1 (Tatooine's Tanis Venn's droids, `k_ptat_tandrduse`). −1
/// ("no string matched") before it has had one.
fn listen_pattern(state: &State, who: ObjectId) -> i32 {
    state
        .last
        .get(&(who.0, last::PATTERN))
        .map_or(-1, |bits| *bits as i32)
}

/// The game's clock as `GetTimeHour` … `GetTimeMillisecond` read it, sim
/// time `now_ms` in: an hour lasts `minutes_per_hour` real minutes
/// (`rules::scripts::clock::MINUTES_PER_HOUR` where the IFO does not say),
/// a minute of it is counted up to that, a
/// second is a real one. The day starts at hour 0 [verify: the IFO's
/// `Mod_StartHour`]; only the swoop's timer reads it, by differences.
fn clock(now_ms: u64, minutes_per_hour: u8, which: Bound) -> i32 {
    let per_hour = u64::from(if minutes_per_hour == 0 {
        rules::scripts::clock::MINUTES_PER_HOUR
    } else {
        minutes_per_hour
    });
    let minutes = now_ms / 60_000;
    let value = match which {
        Bound::GetTimeHour => minutes / per_hour % 24,
        Bound::GetTimeMinute => minutes % per_hour,
        Bound::GetTimeSecond => now_ms / 1000 % 60,
        _ => now_ms % 1000,
    };
    value as i32
}

/// Good and evil as scripts see them (`ALIGNMENT_*`, the same in both
/// games' `nwscript.nss`).
pub(crate) mod alignment {
    pub const NEUTRAL: i32 = 1;
    pub const LIGHT_SIDE: i32 = 2;
    pub const DARK_SIDE: i32 = 3;

    /// The `ALIGNMENT_*` of a value (`GetAlignmentGoodEvil`).
    pub fn side(value: u8) -> i32 {
        use crate::combat::sheet::Side;
        match crate::combat::sheet::side(value) {
            Side::Light => LIGHT_SIDE,
            Side::Dark => DARK_SIDE,
            Side::Neutral => NEUTRAL,
        }
    }

    /// `value` moved `shift` toward a side (`AdjustAlignment`), within 0 to
    /// 100; toward neutral it stops at 50.
    pub fn shifted(value: u8, toward: i32, shift: i32) -> u8 {
        let (value, shift) = (i32::from(value), shift.max(0));
        let neutral = i32::from(crate::combat::sheet::NEUTRAL);
        let moved = match toward {
            LIGHT_SIDE => value + shift,
            DARK_SIDE => value - shift,
            NEUTRAL if value > neutral => (value - shift).max(neutral),
            NEUTRAL => (value + shift).min(neutral),
            _ => value,
        };
        moved.clamp(0, 100) as u8
    }
}

/// Whether `script` run for `who` is its own AI: one of its AI event
/// hooks (`AI_HOOKS`). A user-defined event that run signals to itself is
/// its AI's too, and so is its dialogue hook answering a heard line
/// (`Pending::ai`).
pub(super) fn own_ai(view: &View, who: ObjectId, script: &str) -> bool {
    AI_HOOKS
        .iter()
        .any(|hook| view.hook(who, *hook).as_deref() == Some(script))
}

/// The games' generic combat scripts, one name a line
/// (`data/ai_generic_scripts.txt`).
const GENERIC_SCRIPTS: &str = include_str!("../../../../data/ai_generic_scripts.txt");
/// The scripts whose talents an enemy always keeps, one name a line
/// (`data/ai_kept_scripts.txt`).
const KEPT_SCRIPTS: &str = include_str!("../../../../data/ai_kept_scripts.txt");

/// Whether `script` is named in `list`, in any case. A name in the list
/// that ends in `*` matches every script whose name begins with the rest.
/// Empty lines and lines that begin with `#` are skipped.
fn listed(list: &str, script: &str) -> bool {
    let script = script.to_ascii_lowercase();
    list.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .any(|line| match line.strip_suffix('*') {
            Some(start) => script.starts_with(start),
            None => script == line,
        })
}

/// Whether `script` is one of the games' generic combat scripts and not one
/// whose talents are always kept. An enemy's Force powers and items from
/// such a script are left to the engine's chooser
/// (`Engine::leaves_talent_to_chooser`).
pub(super) fn generic_combat_script(script: &str) -> bool {
    listed(GENERIC_SCRIPTS, script) && !listed(KEPT_SCRIPTS, script)
}

/// A creature's AI event hooks: what they queue on a companion a guest
/// drives is skipped (`Engine::own_ai_on_driven`).
const AI_HOOKS: [Hook; 9] = [
    Hook::Heartbeat,
    Hook::EndDialogue,
    Hook::Notice,
    Hook::EndRound,
    Hook::Damaged,
    Hook::Attacked,
    Hook::SpellCastAt,
    Hook::Disturbed,
    Hook::Blocked,
];

/// The `TALKVOLUME_*` constants, in the order of their reaches
/// (`rules::scripts::talk::VOLUME_REACH`, metres). A creature hears no
/// farther than its own hearing besides (`speak`).
const VOLUMES: [&str; 5] = [
    "TALKVOLUME_TALK",
    "TALKVOLUME_WHISPER",
    "TALKVOLUME_SHOUT",
    "TALKVOLUME_SILENT_TALK",
    "TALKVOLUME_SILENT_SHOUT",
];

fn volume_reach_with_rules(library: &Library, volume: i32, book: &rules::RuleBook) -> f32 {
    let reaches = book.scripts.talk.volume_reach;
    VOLUMES
        .iter()
        .zip(reaches)
        .find(|(name, _)| library.constant(name) == Some(volume))
        .map_or(reaches[0], |(_, reach)| reach)
}

/// A talent's `TALENT_TYPE_*` (`GetTypeFromTalent`, the excluded type of
/// `GetCreatureTalentBest`): a Force power's, a feat's.
fn talent_type(library: &Library, talent: Use) -> i32 {
    let name = match talent {
        Use::Power(_) => "TALENT_TYPE_FORCE",
        Use::Feat(_) => "TALENT_TYPE_FEAT",
    };
    library.constant(name).unwrap_or(-1)
}

/// The saves `SAVING_THROW_*` names, by `Modifies::Save`'s number: one
/// save (Fortitude, Reflex, Will) or all of them (`ALL_SAVES`).
const SAVES: [(&str, u8); 3] = [
    ("SAVING_THROW_FORT", 0),
    ("SAVING_THROW_REFLEX", 1),
    ("SAVING_THROW_WILL", 2),
];

/// Whether `cast` is a self-targeted cast with no delivery of JA's (an item
/// its user used on itself, or a power cast from the action bar or by a
/// script on `OBJECT_SELF`): no grenade, cast on its own caster, catching no
/// one by JA's delivery. Its impact's shapes are the world's.
fn own_item_use(_view: &View, cast: &super::Cast) -> bool {
    cast.caught.is_empty()
        && cast.target == cast.caster
        && !crate::combat::grenades::is_grenade(cast.row)
}

/// Whether `text` fits a listen pattern: the same, `**` standing for any
/// run of characters (NWScript's wildcard).
fn heard(pattern: &str, text: &str) -> bool {
    match pattern.split_once("**") {
        None => pattern == text,
        Some((head, rest)) => {
            let Some(text) = text.strip_prefix(head) else {
                return false;
            };
            (0..=text.len())
                .filter(|at| text.is_char_boundary(*at))
                .any(|at| heard(rest, &text[at..]))
        }
    }
}

/// Whether a character is immune to `IMMUNITY_TYPE_*` `immunity` at
/// `now`: an immunity effect on it or one its worn items give (or one to
/// every mind effect), or the Sentinel's Force Immunity feat for fear,
/// stun or paralysis.
fn immune(c: &Character, immunity: u8, now: u64) -> bool {
    use crate::combat::force::crowd::immunity as kinds;
    use crate::combat::sheet::feats;
    let worn = |kind: u8| c.sheet.gear.immune_to(kind);
    let by_effect = worn(immunity)
        || worn(kinds::MIND_SPELLS)
        || c.lasting.iter().flatten().any(|l| {
            l.until > now
                && l.modifies == Modifies::Immunity
                && (l.of == immunity || l.of == kinds::MIND_SPELLS)
        });
    let feat = match immunity {
        kinds::FEAR => Some(feats::FORCE_IMMUNITY_FEAR),
        kinds::STUN => Some(feats::FORCE_IMMUNITY_STUN),
        kinds::PARALYSIS => Some(feats::FORCE_IMMUNITY_PARALYSIS),
        _ => None,
    };
    by_effect || feat.is_some_and(|feat| c.sheet.feats.has(feat))
}

/// Whether a character is immune to `IMMUNITY_TYPE_*` `immunity` by its
/// effects and worn items alone, an immunity to all counting (TSL's
/// `GetEffectImmunity`): no feats, no mind umbrella.
pub(crate) fn immune_effect(c: &Character, immunity: u8, now: u64) -> bool {
    c.sheet.gear.immune_to(immunity)
        || c.lasting.iter().flatten().any(|l| {
            l.until > now && l.modifies == Modifies::Immunity && (l.of == immunity || l.of == 0)
        })
}

/// Whether the engine's chooser can cast the power or item spell of `row`
/// (`Engine::leaves_talent_to_chooser`). These are the first-party powers
/// and item spells it knows by row, and a row its kind of power can be read
/// for (`choose::kind_of`) that casts by its impact script alone
/// (`force::scripted`) or that a mod gave a shape (`force::Shapes`).
pub fn chooser_casts(library: &Library, row: u16) -> bool {
    use crate::combat::{choose, force, items, spells};
    let shaped = library.shapes().of_row(row).is_some();
    spells::kind_of_row(row).is_some()
        || items::use_of(row).is_some()
        || ((shaped || force::scripted(Some(library), row))
            && choose::kind_of(row, library.spell_facts(row)).is_some())
}

/// What power `row` costs `thing`, a character, now (hundredths of FP;
/// `ModuleData::power_cost`: in K1, a party member applies `forceadjust.2da`
/// and truncates with no Charisma ease, floor, room rating, or Form; in TSL,
/// adjustments by alignment, Charisma, room Force rating, floor of 1, and Form
/// apply); `None` for a row the table lacks. `library` says which power each
/// row casts as (`force::Shapes`).
pub(super) fn cast_cost(view: &View, thing: &Thing, row: u16, library: &Library) -> Option<i32> {
    let c = thing.character.as_ref()?;
    view.module
        .power_cost(row, &c.sheet, c.party, thing.position, library.shapes())
        .map(|cost| cost * HUNDREDTHS)
}

/// Whether `thing`, a character, knows power `row` and can pay for it now:
/// its cost (`cast_cost`) within its FP, or under TSL's Force Body its
/// share there and as much from more than its last hit point
/// (`effects::can_pay`), as `GetHasSpell` and the check a combat round
/// makes before it casts have it (one it cannot pay for is not cast).
pub(super) fn can_cast(view: &View, thing: &Thing, row: u16, library: &Library) -> bool {
    let Some(c) = thing
        .character
        .as_ref()
        .filter(|c| crate::combat::force::with_companion_feats(c.powers, &c.feats).has(row))
    else {
        return false;
    };
    let hp = thing.hp.map_or(0, |(hp, _)| hp * HUNDREDTHS);
    cast_cost(view, thing, row, library).is_some_and(|cost| {
        crate::combat::effects::can_pay(&c.lasting, (c.fp, hp), cost, view.now_ms)
    })
}

/// `who` stops what it does and fights no more: its queue cleared (unless
/// not commandable), any combat round not yet begun dropped, out of combat.
fn stop(state: &mut State, out: &mut Out, view: &View, who: ObjectId) {
    if !state.uncommandable.contains(&who.0) {
        clear_queue(state, view, who);
    }
    state
        .strikes
        .retain(|strike| strike.by != who || strike.began);
    out.changes.push(Change::CancelCombat { who });
}

/// `who`'s queue cleared (`State::clear_queue`).
fn clear_queue(state: &mut State, view: &View, who: ObjectId) {
    let host = view.host(&state.party);
    state.clear_queue(who, host);
}

/// `caller` gives up (`SurrenderToEnemies`; Calo Nord when Davik falls,
/// before his conversation), as K1 documents it: it and every creature
/// within `SURRENDER_REACH` stop what they do and fight no more; its enemies there
/// regard it as neutral (here it joins the neutral faction: KOTOR's
/// personal standing is not kept); unless it `keeps` (`SurrenderRetainBuffs`)
/// those stopped lose the effects they put on themselves. A player's
/// character never does (TSL's executable).
pub(super) fn surrender(
    view: &View,
    state: &mut State,
    out: &mut Out,
    caller: ObjectId,
    keeps: bool,
    book: &rules::RuleBook,
) {
    let Some(from) = view
        .thing(caller)
        .filter(|thing| thing.character.is_some())
        .map(|thing| thing.position)
    else {
        return;
    };
    if view.main_characters(&state.party).contains(&caller) {
        return;
    }
    out.set_faction(caller, crate::combat::sheet::factions::NEUTRAL);
    let after = state.applied.len() as u32;
    let reach = book.scripts.fights.surrender_reach;
    for thing in view.things {
        let Some(c) = &thing.character else {
            continue;
        };
        if thing.id != caller && distance(from, thing.position) > reach {
            continue;
        }
        stop(state, out, view, thing.id);
        if !keeps {
            for lasting in c.lasting.iter().flatten().filter(|l| l.by == thing.id.0) {
                state.removed.push((thing.id.0, Some(lasting.id), after));
            }
        }
    }
    state
        .strikes
        .retain(|strike| strike.target != caller || strike.began);
}

/// Whether lasting effect `lasting` is the same as `effect` as TSL's
/// `RemoveEffectByExactMatch` compares them: of one kind, with the same
/// first two numbers (for a modifier, what it changes and by how much; a
/// regeneration's hit points and interval; a state's number and cutscene
/// flag; a visual's row). A link matches nothing.
fn exact_match(effect: &Effect, lasting: &Lasting) -> bool {
    if let Effect::Marked(_, effect) = effect {
        return exact_match(effect, lasting);
    }
    let numbers = (lasting.modifies, lasting.of, lasting.amount);
    match *effect {
        // A faction modifier's slot keeps the faction it replaced in `of`.
        Effect::Modifier {
            modifies: Modifies::Faction,
            amount,
            ..
        } => (lasting.modifies, lasting.amount) == (Modifies::Faction, amount),
        Effect::Modifier {
            modifies,
            amount,
            of,
        } => numbers == (modifies, of, amount),
        Effect::State { state, cutscene } => {
            numbers == (Modifies::State, state, i16::from(cutscene))
        }
        Effect::Visual { row: Some(row), .. } => numbers == (Modifies::Visual, 0, row as i16),
        _ => false,
    }
}

/// The immunity a save of `SAVING_THROW_TYPE_*` `kind` meets, if any.
fn save_immunity(library: &Library, kind: i32) -> Option<u8> {
    use crate::combat::force::crowd::immunity;
    [
        ("SAVING_THROW_TYPE_FEAR", immunity::FEAR),
        ("SAVING_THROW_TYPE_MIND_AFFECTING", immunity::MIND_SPELLS),
        ("SAVING_THROW_TYPE_POISON", immunity::POISON),
        ("SAVING_THROW_TYPE_PARALYSIS", immunity::PARALYSIS),
    ]
    .iter()
    .find(|(name, _)| library.constant(name) == Some(kind))
    .map(|(_, immunity)| *immunity)
}

/// The kinds of walk `GetFirst…`/`GetNext…` keep (`Iterators`).
mod walk {
    pub const AREA: u8 = 0;
    pub const PERSISTENT: u8 = 1;
    pub const SHAPE: u8 = 2;
    pub const EFFECTS: u8 = 3;
    pub const INVENTORY: u8 = 4;
    pub const MAIN_CHARACTERS: u8 = 5;
    /// Keyed by the faction (`GetFirstFactionMember`), not the caller.
    pub const FACTION: u8 = 6;
}

/// `GetEffectType`'s `EFFECT_TYPE_*` name for a lasting effect.
fn effect_type(modifies: Modifies, amount: i16) -> &'static str {
    let up = amount >= 0;
    match modifies {
        Modifies::Ability if up => "EFFECT_TYPE_ABILITY_INCREASE",
        Modifies::Ability => "EFFECT_TYPE_ABILITY_DECREASE",
        Modifies::Defence if up => "EFFECT_TYPE_AC_INCREASE",
        Modifies::Defence => "EFFECT_TYPE_AC_DECREASE",
        Modifies::Save if up => "EFFECT_TYPE_SAVING_THROW_INCREASE",
        Modifies::Save => "EFFECT_TYPE_SAVING_THROW_DECREASE",
        Modifies::Attack if up => "EFFECT_TYPE_ATTACK_INCREASE",
        Modifies::Attack => "EFFECT_TYPE_ATTACK_DECREASE",
        Modifies::Damage if up => "EFFECT_TYPE_DAMAGE_INCREASE",
        Modifies::Damage => "EFFECT_TYPE_DAMAGE_DECREASE",
        Modifies::Resistance => "EFFECT_TYPE_DAMAGE_RESISTANCE",
        Modifies::DamageImmunity if up => "EFFECT_TYPE_DAMAGE_IMMUNITY_INCREASE",
        Modifies::DamageImmunity => "EFFECT_TYPE_DAMAGE_IMMUNITY_DECREASE",
        Modifies::Immunity => "EFFECT_TYPE_IMMUNITY",
        Modifies::Speed if up => "EFFECT_TYPE_MOVEMENT_SPEED_INCREASE",
        Modifies::Speed => "EFFECT_TYPE_MOVEMENT_SPEED_DECREASE",
        // The executables' table names no type for its attacks; haste is
        // its own.
        Modifies::Attacks => "EFFECT_TYPE_INVALIDEFFECT",
        Modifies::Haste => "EFFECT_TYPE_HASTE",
        Modifies::Concealment => "EFFECT_TYPE_CONCEALMENT",
        Modifies::SpellImmunity => "EFFECT_TYPE_SPELL_IMMUNITY",
        Modifies::Invisibility => "EFFECT_TYPE_INVISIBILITY",
        Modifies::DamageReduction => "EFFECT_TYPE_DAMAGE_REDUCTION",
        // No `EFFECT_TYPE_…` names one in either game's nwscript.nss.
        Modifies::DamageShield => "EFFECT_TYPE_INVALIDEFFECT",
        // Nor does the executables' table (`GetEffectTypeScriptConstant`).
        Modifies::BlasterDeflection | Modifies::AssuredDeflection => "EFFECT_TYPE_INVALIDEFFECT",
        Modifies::Skill if up => "EFFECT_TYPE_SKILL_INCREASE",
        Modifies::Skill => "EFFECT_TYPE_SKILL_DECREASE",
        Modifies::AssuredHit => "EFFECT_TYPE_ASSUREDHIT",
        Modifies::ForceResistance => "EFFECT_TYPE_FORCE_RESISTANCE_INCREASE",
        // K1 names no type for it.
        Modifies::ForcePoints => "EFFECT_TYPE_INVALIDEFFECT",
        Modifies::Visual => "EFFECT_TYPE_VISUALEFFECT",
        Modifies::Vitality => "EFFECT_TYPE_TEMPORARY_HITPOINTS",
        Modifies::Poison => "EFFECT_TYPE_POISON",
        Modifies::Disguise => "EFFECT_TYPE_DISGUISE",
        Modifies::TrueSeeing => "EFFECT_TYPE_TRUESEEING",
        Modifies::Blind => "EFFECT_TYPE_BLINDNESS",
        Modifies::Regenerate => "EFFECT_TYPE_REGENERATE",
        // KOTOR's `EFFECT_ICON` has no `EFFECT_TYPE_*` of its own.
        Modifies::Icon => "EFFECT_TYPE_INVALIDEFFECT",
        // TSL's executable names no type for these (a state's is its own,
        // `GetEffectType`).
        Modifies::State
        | Modifies::Fury
        | Modifies::ForceSight
        | Modifies::ForceBody
        | Modifies::BodyFuel
        | Modifies::PsychicStatic
        | Modifies::Faction
        | Modifies::VpRegen
        | Modifies::FpRegen
        | Modifies::Knockdown => "EFFECT_TYPE_INVALIDEFFECT",
        Modifies::Hold => "EFFECT_TYPE_PARALYZE",
    }
}

/// How one character regards another (`repute.2da`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Regard {
    Friend,
    Enemy,
    Neutral,
}

pub(super) const REGARDS: [(&str, Regard); 3] = [
    ("REPUTATION_TYPE_FRIEND", Regard::Friend),
    ("REPUTATION_TYPE_ENEMY", Regard::Enemy),
    ("REPUTATION_TYPE_NEUTRAL", Regard::Neutral),
];

/// How near `ActionStartConversation` brings its speaker (metres).
pub const CONVERSATION_RANGE: f32 = rules::scripts::talk::CONVERSATION_RANGE;
/// How near `ActionMoveToLocation` comes to its place (metres): it takes
/// no range; `ActionMoveToObject`'s default `fRange`.
#[allow(dead_code)]
pub const MOVE_TO_LOCATION_RANGE: f32 = rules::scripts::moves::MOVE_TO_LOCATION_RANGE;
/// The looping `ANIMATION_…` constants (the low range) a negative duration
/// plays at once, outside the queue, until something else plays: each
/// executable's own range, TSL's the longer (its chair sits, meditations
/// and choke).
const LOOPS_AT_ONCE: u16 = 32;
const LOOPS_AT_ONCE_TSL: u16 = 46;

/// The host scripts run against: the library, the view, the state.
pub(super) struct Engine<'a> {
    pub(super) library: &'a Library,
    pub(super) view: &'a View<'a>,
    pub(super) state: &'a mut State,
    pub(super) rng: &'a mut SimRng,
    pub(super) report: &'a mut Report,
    pub(super) out: &'a mut Out,
    pub(super) book: &'a rules::RuleBook,
    pub(super) iterators: &'a mut super::Iterators,
    /// The cast whose impact runs, if this is one.
    pub(super) spell: Option<&'a super::Cast>,
    /// The running script (whose code deferred blocks are).
    pub(super) script: &'a str,
    pub(super) event: Event,
    pub(super) depth: u8,
    /// This run showed the upgrade bench: the code it defers from then on
    /// waits for the bench to close (`Delayed::bench`).
    pub(super) benched: bool,
    /// The saves this run's targets failed, each with whom it was against
    /// (`oSaveVersus`): a hold it applies after rolls that save each round.
    pub(super) failed: Vec<(ObjectId, ObjectId, crate::combat::force::HoldSave)>,
    /// The walk over the party this run is on (`party_walk`).
    pub(super) walk: Option<super::party_walk::Walk>,
}

/// An argument by place, of a type the VM checked.
pub(super) fn int(args: &[Value], at: usize) -> i32 {
    match args.get(at) {
        Some(Value::Int(v)) => *v,
        _ => 0,
    }
}

pub(super) fn float(args: &[Value], at: usize) -> f32 {
    match args.get(at) {
        Some(Value::Float(v)) => *v,
        _ => 0.0,
    }
}

pub(super) fn text(args: &[Value], at: usize) -> &str {
    match args.get(at) {
        Some(Value::String(v)) => v,
        _ => "",
    }
}

pub(super) fn object(args: &[Value], at: usize) -> ObjectId {
    match args.get(at) {
        Some(Value::Object(v)) => *v,
        _ => ObjectId::INVALID,
    }
}

pub(super) fn vector(args: &[Value], at: usize) -> [f32; 3] {
    match args.get(at) {
        Some(Value::Vector(v)) => *v,
        _ => [0.0; 3],
    }
}

/// A talent as a value: 0 none, else one more than its row, feats from
/// `FEAT_TALENTS` on.
const FEAT_TALENTS: u32 = 0x1_0001;

fn talent_value(talent: Option<Use>) -> Value {
    Value::Talent(Handle(match talent {
        None => 0,
        Some(Use::Power(row)) => 1 + u32::from(row),
        Some(Use::Feat(row)) => FEAT_TALENTS + u32::from(row),
    }))
}

fn talent(args: &[Value], at: usize) -> Option<Use> {
    match args.get(at) {
        Some(Value::Talent(Handle(n))) if *n >= FEAT_TALENTS => {
            u16::try_from(n - FEAT_TALENTS).ok().map(Use::Feat)
        }
        Some(Value::Talent(Handle(n))) if *n > 0 => u16::try_from(n - 1).ok().map(Use::Power),
        _ => None,
    }
}

fn handle(args: &[Value], at: usize) -> Handle {
    match args.get(at) {
        Some(Value::Location(h) | Value::Event(h)) => *h,
        _ => Handle(0),
    }
}

fn action(args: &[Value], at: usize) -> Option<Deferred> {
    match args.get(at) {
        Some(Value::Action(deferred)) => Some((**deferred).clone()),
        _ => None,
    }
}

pub(super) fn string(text: impl Into<String>) -> Value {
    Value::String(Arc::from(text.into()))
}

pub(super) fn truth(value: bool) -> Value {
    Value::Int(i32::from(value))
}

/// How a thing `DestroyObject` takes out of the world is drawn going
/// (KOTOR's executable: the call sets the object's no-fade flag and its
/// delay until the fade, in ms, then queues its destroy event after
/// `fDelay`; the server removes it then, and the client fades the model it
/// holds): a creature or placeable is drawn whole for `fDelayUntilFade`,
/// then fades out over the engine's fade (`remains.fade_ms`), unless
/// `bNoFade`; anything else is not drawn after.
pub(super) fn destroy_going(
    kind: Option<ObjectKind>,
    no_fade: bool,
    until_fade: f32,
    book: &rules::RuleBook,
) -> Option<Going> {
    let fades = matches!(kind, Some(ObjectKind::Creature | ObjectKind::Placeable));
    (fades && !no_fade).then(|| {
        Going::Departs(Departure {
            whole_ms: seconds_ms(until_fade),
            fade_ms: book.items.remains.fade_ms,
        })
    })
}

pub(super) fn seconds_ms(seconds: f32) -> u32 {
    (seconds.fmax(0.0) * 1000.0).round() as u32
}

/// Who holds `item` (`GetItemPossessor`): the first PC for the party's
/// own, none for one on the floor or unknown.
fn possessor(state: &State, view: &View, item: ObjectId) -> ObjectId {
    match state.items.get(&item.0) {
        Some(held) if held.holder == inventory::PARTY => view.first_main_character(&state.party),
        Some(held) if held.holder == AREA.0 => ObjectId::INVALID,
        Some(held) => ObjectId(held.holder),
        None => ObjectId::INVALID,
    }
}

/// Whether `animation` asked for `seconds` plays at once and loops until
/// something else plays (`u32::MAX`). That is a looping constant of the low
/// range given a negative duration. In TSL it is also an `animations.2da`
/// row that the table marks looping, which a script plays as 10 000 and the
/// row: Visas lies on the Ebon Hawk's medical bed in `dead3`, played with
/// a duration of -1 by `a_visasarrives`.
fn loops_on(animation: u16, seconds: f32, tsl: bool) -> bool {
    use crate::combat::idle::LOOPED_ROWS;
    let last = if tsl {
        LOOPS_AT_ONCE_TSL
    } else {
        LOOPS_AT_ONCE
    };
    let looped_row = tsl && (LOOPED_ROWS..u16::MAX).contains(&animation);
    (animation <= last || looped_row) && seconds < 0.0
}

/// How long `animation` (an `ANIMATION_…` constant) asked for `seconds` at
/// `speed` plays (ms), its clip `clip` ms long on the body where known: a
/// looping one given a duration exactly that, whatever the speed; one that
/// `loops_on` until replaced; any other one play of its clip at the speed
/// (a fire-and-forget clip, or a duration of 0 or less), `ANIMATION_MS`
/// with no length. A speed of 0 plays at 1 [verify].
fn animation_ms(
    animation: u16,
    (speed, seconds): (f32, f32),
    clip: Option<u32>,
    tsl: bool,
    book: &rules::RuleBook,
) -> u32 {
    use crate::combat::idle::{FIRE_AND_FORGET, LOOPED_ROWS};
    let looping = !(FIRE_AND_FORGET..LOOPED_ROWS).contains(&animation);
    if looping && seconds > 0.0 {
        seconds_ms(seconds)
    } else if loops_on(animation, seconds, tsl) {
        u32::MAX
    } else {
        let speed = if speed == 0.0 { 1.0 } else { speed.abs() };
        clip.map_or(book.scripts.animations.unknown_ms, |ms| {
            (ms as f32 / speed).round() as u32
        })
    }
}

/// An object id as a value, `INVALID` for none.
pub(super) fn maybe(id: Option<ObjectId>) -> Value {
    Value::Object(id.unwrap_or(ObjectId::INVALID))
}

/// Whether `module`'s global catalogue (`ModuleData::globals`) declares
/// `name` (any case) as a `kind` global; any is, without a catalogue.
pub(super) fn declared(module: &ModuleData, name: &str, kind: Global) -> bool {
    module.globals.is_empty() || module.globals.get(&key(name)) == Some(&kind)
}
impl Engine<'_> {
    /// The row `target` answers `caller`'s `CutsceneAttack` of `row` with,
    /// as the script's result (`answer`) says (`combat::rounds::Table::
    /// answer`), `combat::rounds::NONE` for none.
    fn cutscene_answer(
        &self,
        view: &View,
        (caller, target): (ObjectId, ObjectId),
        row: u16,
        answer: crate::combat::rounds::Answer,
    ) -> u16 {
        use crate::combat::rounds::{NONE, Side};
        let side = |id| {
            let sheet = view.thing(id)?.character.as_ref()?.sheet;
            let creature = view.facts(id).is_some_and(|facts| facts.strike.is_some());
            Some((sheet, creature))
        };
        let (Some(_), Some((sheet, creature))) = (side(caller), side(target)) else {
            return NONE;
        };
        let target = Side {
            sheet: &sheet,
            creature,
        };
        self.library
            .rounds()
            .answer(row, answer, target)
            .unwrap_or(NONE)
    }

    pub(super) fn trace(&mut self, text: &str) {
        let line = format!("{} {text}", super::trace_log::time(self.view.now_ms));
        self.report.line(line);
    }

    /// Traces that `script` starts for `caller`, as `deferred` code or not.
    pub(super) fn trace_run(&mut self, script: &str, caller: ObjectId, deferred: bool) {
        self.report
            .trace
            .run(self.view.now_ms, script, caller, deferred);
    }

    /// The `nth` (from 0) object tagged `tag` (`script::tagged`), of
    /// `kind` when given.
    fn by_tag(&self, tag: &str, nth: i32, kind: Option<ObjectKind>) -> ObjectId {
        self.tagged(tag)
            .filter(|tagged| kind.is_none_or(|kind| tagged.kind == Some(kind)))
            .nth(usize::try_from(nth).unwrap_or(usize::MAX))
            .map_or(ObjectId::INVALID, |tagged| tagged.id)
    }

    /// Every object tagged `tag` (`script::tagged`), then the items lying
    /// on this area's floor so tagged.
    fn tagged<'a>(&'a self, tag: &str) -> impl Iterator<Item = super::Tagged> + 'a {
        let catalog = self.library.items();
        let wanted = key(tag);
        let wanted_held = wanted.clone();
        let lying = self
            .state
            .lying_in(&self.view.module.name)
            .filter(move |(id, _)| {
                self.state
                    .items
                    .get(id)
                    .and_then(|item| self.state.item_facts(catalog, &item.template))
                    .is_some_and(|facts| facts.tag == wanted)
            })
            .map(|(id, lying)| super::Tagged {
                id: ObjectId(id),
                kind: None,
                at: lying.at,
            });
        // Then the items held here, as the games keep every item an object
        // (a key or a datapad in a pocket is found): the party's, at the
        // first main character, and those of an object in this area, at it. TSL's
        // Czerka droid B-4D4 asks whether Opo Chano's credentials are
        // anywhere (`c_havecreds`: `GetObjectByTag("DroidTechCreds")`).
        let pc = self.view.first_main_character(&self.state.party);
        let held = self
            .state
            .items
            .iter()
            .filter(move |(_, item)| {
                self.state
                    .item_facts(catalog, &item.template)
                    .is_some_and(|facts| facts.tag == wanted_held)
            })
            .filter_map(move |(id, item)| {
                let at = if item.holder == crate::inventory::PARTY {
                    self.position(pc)?
                } else {
                    self.position(ObjectId(item.holder))?
                };
                Some(super::Tagged {
                    id: ObjectId(*id),
                    kind: None,
                    at,
                })
            });
        tagged(self.view, self.out, tag).chain(lying).chain(held)
    }

    /// The `nth` (from 1) nearest object to `from` tagged `tag`, but itself.
    /// Only the area's objects count, the items lying on its floor among
    /// them: TSL's executable searches the area's own list of objects, which
    /// holds no item in anyone's inventory [verify in K1's exe]. Taris's
    /// duel destroys the pistol
    /// Duncan dropped (`k_ptar_fight`), not the one he carries.
    fn nearest_by_tag(&self, tag: &str, from: ObjectId, nth: i32) -> ObjectId {
        let Some(origin) = self.position(from) else {
            return ObjectId::INVALID;
        };
        let held = |id: ObjectId| {
            self.state
                .items
                .get(&id.0)
                .is_some_and(|item| item.holder != AREA.0)
        };
        let found = self
            .tagged(tag)
            .filter(|tagged| tagged.id != from && !held(tagged.id))
            .map(|tagged| (distance(origin, tagged.at), tagged.id))
            .collect();
        nth_nearest(found, nth)
    }

    /// An `ACTION_*` constant's value; `ACTION_INVALID`'s for one the
    /// catalogue lacks.
    fn action_value(&self, name: &str) -> Value {
        let value = |name| self.library.constant(name);
        Value::Int(
            value(name)
                .or_else(|| value("ACTION_INVALID"))
                .unwrap_or(-1),
        )
    }

    pub(super) fn character(&self, id: ObjectId) -> Option<Character> {
        self.view.thing(id)?.character
    }

    /// `id`'s classes and its levels in each, as this step's scripts leave
    /// them: a class `AddMultiClass` gave earlier in the step counts at
    /// once, as both games' do (`State::careers`, else the view's).
    fn classes_now(&self, id: ObjectId) -> Option<[(u8, u8); 2]> {
        let character = self.character(id)?;
        Some(match self.state.careers.get(&id.0) {
            Some(career) => {
                std::array::from_fn(|at| career.get(at).copied().unwrap_or((u8::MAX, 0)))
            }
            None => character.classes,
        })
    }

    /// `id`'s standard faction: a character's, as this step's scripts leave
    /// it (`Out::faction`); a door's or placeable's a script gave it
    /// (`State::factions`); a laid mine's, its layer's
    /// (`TrapState::faction`); else a door's, placeable's or trap's as its
    /// data sets it (Tatooine's "Sandperson Faction" placeable).
    fn faction(&self, id: ObjectId) -> Option<u8> {
        self.out
            .faction(self.view, id)
            .or_else(|| self.state.factions.get(&id.0).copied())
            .or_else(|| self.state.traps.get(&id.0).and_then(|kept| kept.faction))
            .or_else(|| {
                self.instance(id)
                    .map(|facts| facts.faction)
                    .filter(|faction| *faction != 0)
            })
    }

    /// How `from` regards `to` by their factions (a trap's as its script
    /// asks, `k_trp_generic`'s `GetIsNeutral`), as `module::relation` has
    /// it: two members of the party are friends, and a member of the party
    /// (a TSL puppet that joined too) stands as the player's faction.
    fn regard(&self, from: ObjectId, to: ObjectId) -> Option<Regard> {
        let side = |id: ObjectId| {
            let puppet =
                (self.state.party.puppet_creatures()).any(|(_, creature)| creature == id.0);
            Some(crate::module::Side {
                id: id.0,
                faction: self.faction(id)?,
                party: puppet || super::in_party(self.view, self.state, id),
            })
        };
        let (from, to) = (side(from)?, side(to)?);
        if from.party && to.party {
            return Some(Regard::Friend);
        }
        let (from, to) = (
            crate::module::party_faction(from),
            crate::module::party_faction(to),
        );
        let repute = self.view.module.repute.with(&self.state.reputation);
        Some(if repute.hostile(from, to) {
            Regard::Enemy
        } else if repute.friendly(from, to) {
            Regard::Friend
        } else {
            Regard::Neutral
        })
    }

    /// `GetNearestCreature`: the `nth` (from 1) nearest character to
    /// `target` but itself meeting every criterion given. The dead (and
    /// the downed, at 0 HP) only when a criterion asks about life
    /// (`CREATURE_TYPE_IS_ALIVE`), as the original engine leaves them out
    /// (xoreos' KOTOR area skips them) [verify]: else a creature's AI
    /// picks a fallen foe nearer than a standing one and attacks nobody.
    fn nearest_creature(&self, args: &[Value]) -> ObjectId {
        let target = object(args, 2);
        let Some(from) = self.view.thing(target) else {
            return ObjectId::INVALID;
        };
        let criteria =
            [(0, 1), (4, 5), (6, 7)].map(|(kind, value)| (int(args, kind), int(args, value)));
        let about_life = criteria
            .iter()
            .any(|(kind, _)| self.library.criteria.get(kind) == Some(&Criterion::Alive));
        let found: Vec<(f32, ObjectId)> = self
            .view
            .things
            .iter()
            .filter(|thing| thing.id != target && thing.character.is_some())
            .filter(|thing| about_life || thing.hp.is_some_and(|(hp, _)| hp > 0))
            .filter(|thing| {
                criteria
                    .iter()
                    .all(|&(kind, value)| self.meets(thing, target, kind, value))
            })
            .map(|thing| (distance(from.position, thing.position), thing.id))
            .collect();
        nth_nearest(found, int(args, 3))
    }

    /// Whether `thing` meets a `GetNearestCreature` criterion seen from
    /// `target`; a criterion not named (−1) always. An effect criterion
    /// asks after a lasting effect of that spell (as `GetHasSpellEffect`).
    fn meets(&self, thing: &Thing, target: ObjectId, kind: i32, value: i32) -> bool {
        let Some(criterion) = self.library.criteria.get(&kind) else {
            return true;
        };
        match criterion {
            Criterion::Race => thing.character.is_some_and(|c| i32::from(c.race) == value),
            Criterion::PlayerChar => (value != 0) == self.main_characters().contains(&thing.id),
            Criterion::Class => thing.character.is_some_and(|c| {
                c.classes
                    .iter()
                    .any(|&(class, levels)| levels > 0 && i32::from(class) == value)
            }),
            Criterion::HasEffect | Criterion::LacksEffect => {
                let has = thing.character.is_some_and(|c| {
                    c.lasting
                        .iter()
                        .flatten()
                        .any(|l| i32::from(l.spell) == value)
                });
                has == matches!(criterion, Criterion::HasEffect)
            }
            Criterion::Reputation => {
                let wanted = REGARDS
                    .iter()
                    .zip(self.library.regards)
                    .find(|(_, constant)| *constant == Some(value))
                    .map(|((_, regard), _)| *regard);
                wanted.is_some() && wanted == self.regard(target, thing.id)
            }
            Criterion::Alive => (value != 0) == thing.hp.is_some_and(|(hp, _)| hp > 0),
            Criterion::Perception => {
                let Some(&(seen, heard)) = self.library.perceptions.get(&value) else {
                    return false;
                };
                let perceived = self.state.perceived.get(&target.0);
                let has = |ids: fn(&super::Perceived) -> &Vec<u32>| {
                    perceived.is_some_and(|p| ids(p).contains(&thing.id.0))
                };
                seen.is_none_or(|seen| seen == has(|p| &p.seen))
                    && heard.is_none_or(|heard| heard == has(|p| &p.heard))
            }
        }
    }

    /// A talent's facts (`spells.2da` or `feat.2da`).
    fn facts(&self, talent: Use) -> super::Talent {
        let (table, row) = match talent {
            Use::Power(row) => (&self.library.talents.spells, row),
            Use::Feat(row) => (&self.library.talents.feats, row),
        };
        table
            .get(usize::from(row))
            .copied()
            .unwrap_or_else(super::Talent::default)
    }

    /// Whether character `who` knows power `row` and can pay for it now
    /// (`can_cast`).
    fn can_cast(&self, who: ObjectId, row: u16) -> bool {
        self.view
            .thing(who)
            .is_some_and(|thing| can_cast(self.view, thing, row, self.library))
    }

    /// Whether `who` has `talent` and can use it now: a power it knows and
    /// can pay for, or an item's spell with a use left; a feat it has.
    fn has_talent(&self, who: ObjectId, talent: Use) -> bool {
        let Some(c) = self.character(who) else {
            return false;
        };
        match talent {
            Use::Power(row) => {
                self.can_cast(who, row)
                    || self
                        .state
                        .item_talent(self.library.items(), self.view, who, row)
                        .is_some()
            }
            Use::Feat(row) => c.feats.has(row),
        }
    }

    /// `who`'s talents in `category` (each one's code within it: the AI's
    /// codes are masks), but those excluded (`exclude`: a type, `TALENT_TYPE_*`,
    /// and an id or −1 for all of it); powers by row, then feats.
    fn talents_in(&self, who: ObjectId, category: i32, exclude: (i32, i32)) -> Vec<(Use, u8)> {
        let mask = category as u32;
        let powers = (0..Powers::ROWS).map(Use::Power);
        let feats = (0..Feats::ROWS).map(Use::Feat);
        // The category is asked first, because it rules out most talents in
        // less time than it takes to find out whether the character has one.
        powers
            .chain(feats)
            .filter_map(|talent| {
                let facts = self.facts(talent);
                let code = u32::from(facts.category);
                (code != 0 && code & mask == code).then_some((talent, facts.maxcr))
            })
            .filter(|(talent, _)| self.has_talent(who, *talent))
            .filter(|(talent, _)| {
                let (Use::Power(row) | Use::Feat(row)) = *talent;
                let (kind, id) = (talent_type(self.library, *talent), i32::from(row));
                !(exclude.0 == kind && (exclude.1 == -1 || exclude.1 == id))
            })
            .collect()
    }

    /// An effect value for `effect`.
    fn effect_value(&mut self, effect: Effect) -> Value {
        Value::Effect(self.state.effect(effect))
    }

    /// The effect a value is (an empty one's: none).
    fn effect_arg(&self, args: &[Value], at: usize) -> Option<Effect> {
        match args.get(at) {
            Some(Value::Effect(handle)) => self.state.effect_at(*handle).cloned(),
            _ => None,
        }
    }

    /// `effect` applied on `target` by `by` (a `DURATION_TYPE_*`; a
    /// temporary one `seconds` long): what the sim carries out waits for
    /// the next step's pipeline (`script::effects`); visual ones change
    /// nothing; any other part is a gap, by its name.
    pub(super) fn apply_effect(
        &mut self,
        duration: i32,
        effect: Effect,
        (target, at): (ObjectId, Option<[f32; 3]>),
        by: ObjectId,
        seconds: f32,
    ) {
        let named = |name: &str, fallback: i32| self.library.constant(name).unwrap_or(fallback);
        let until = if duration == named("DURATION_TYPE_INSTANT", 0) {
            None
        } else if duration == named("DURATION_TYPE_PERMANENT", 2) {
            Some(u64::MAX)
        } else {
            Some(self.view.now_ms + u64::from(seconds_ms(seconds)))
        };
        // A power's impact that lands more than a visual on someone: it
        // worked (`GetWasForcePowerSuccessful`; a target that resisted or
        // saved is left with the visual alone).
        if let Some(cast) = self.spell
            && effect
                .leaves()
                .iter()
                .any(|leaf| !matches!(leaf, Effect::Visual { .. }))
        {
            self.state
                .last
                .insert((cast.caster.0, last::POWER_LANDED), 1);
        }
        let mut carried = Vec::new();
        // A lasting part applied at once stays, as a permanent one: both
        // executables keep any effect its own apply does not discard, and
        // only a temporary one expires (an assured hit, a sleep).
        let mut kept = Vec::new();
        for leaf in effect.leaves() {
            // A poison takes hold once; its course runs on the character
            // (`combat::items::Poisoned`).
            let at_once = matches!(
                leaf,
                Effect::Damage { .. }
                    | Effect::Heal(_)
                    | Effect::Death
                    | Effect::HealForcePoints(_)
                    | Effect::DamageForcePoints(_)
                    | Effect::Resurrection(_)
                    | Effect::Poison { .. }
                    | Effect::Pushed { .. }
                    | Effect::Knockdown
                    | Effect::ForceJump { .. }
            );
            let lasting = matches!(
                leaf,
                Effect::Modifier { .. }
                    | Effect::Ints { .. }
                    | Effect::Hold(_)
                    | Effect::State { .. }
                    | Effect::Shield { .. }
            );
            match leaf {
                Effect::DeathKept => {
                    self.state.kept.insert(target.0);
                    carried.push(Effect::Death);
                }
                Effect::Visual { row: None, .. } => {}
                Effect::Visual { .. } => carried.push(leaf.clone()),
                // A shield brings its look (the executable's
                // `EffectForceShield` apply: the row's visual for the body's
                // appearance), sharing its id and time.
                Effect::Shield { row, .. } => {
                    let look = (self.library.shield(usize::from(*row)))
                        .and_then(|shield| shield.visual_on(self.view.appearance(target)))
                        .map(|row| Effect::Visual {
                            row: Some(row),
                            from: None,
                            part: 0,
                        });
                    let into = if until.is_some() {
                        &mut carried
                    } else {
                        &mut kept
                    };
                    into.push(leaf.clone());
                    into.extend(look);
                }
                _ if at_once || (lasting && until.is_some()) => carried.push(leaf.clone()),
                _ if lasting => kept.push(leaf.clone()),
                _ => {
                    let what = if until.is_none() {
                        "at once"
                    } else {
                        "lasting"
                    };
                    *self
                        .report
                        .gaps
                        .entry(format!("{} ({what})", leaf.name()))
                        .or_insert(0) += 1;
                }
            }
        }
        if target == ObjectId::INVALID {
            return;
        }
        // A script's push puts its target in a state of being pushed that
        // carries the push's own id and time, in both executables. When that
        // state ends, everything with the id ends with it. So a push applied
        // permanently or at once takes everything linked to it away straight
        // after the push (Brotherhood of Shadow's last boss links a stasis
        // field's look to one), and a temporary push changes nothing.
        let pushed = (effect.leaves().iter()).any(|leaf| matches!(leaf, Effect::Pushed { .. }));
        let now = self.view.now_ms;
        let ends = |until: Option<u64>| match until {
            Some(u64::MAX) if pushed => Some(now),
            until => until,
        };
        for (carried, until) in [(carried, ends(until)), (kept, ends(Some(u64::MAX)))] {
            self.carry((carried, effect.subtype()), (target, at), by, until);
        }
    }

    /// `carried` (an effect's parts the sim carries out) applied on
    /// `target` by `by` until `until`, of `subtype` (`apply_effect`).
    fn carry(
        &mut self,
        (mut carried, subtype): (Vec<Effect>, Subtype),
        (target, at): (ObjectId, Option<[f32; 3]>),
        by: ObjectId,
        until: Option<u64>,
    ) {
        if carried.is_empty() {
            return;
        }
        // A minigame's thing is no character: a visual on it, for a while,
        // goes where the thing is (or the place given), carried by the
        // party's leader (the turret's loss: the Hawk's blasts); a permanent
        // one would outlast the minigame on the leader.
        let (target, at) = match crate::minigame::thing(target.0) {
            Some(_)
                if until != Some(u64::MAX)
                    && carried
                        .iter()
                        .all(|leaf| matches!(leaf, Effect::Visual { .. })) =>
            {
                let there = self.view.minigame_place(target);
                (
                    self.view.party.first().copied().unwrap_or(target),
                    at.or(there),
                )
            }
            _ => (target, at),
        };
        // A mine that a character laid applies its effects as that
        // character, as a grenade's effects are its thrower's. Its damage is
        // then the character's own: the options' damage multipliers scale it
        // like any other attack, and the player who laid it sees the damage
        // number. A mine the area placed has no creator and stays its own.
        let layer = self.state.traps.get(&by.0).and_then(|trap| trap.creator);
        let by = layer.map_or(by, ObjectId);
        let effect = match carried.len() {
            1 => carried.remove(0),
            _ => Effect::Linked(carried),
        }
        .marked(subtype);
        let Some(id) = self.state.next_effect.take() else {
            return;
        };
        let holds = effect
            .leaves()
            .iter()
            .any(|leaf| matches!(leaf, Effect::Hold(_)));
        let save = holds
            .then(|| {
                self.failed
                    .iter()
                    .rev()
                    .find(|(on, versus, _)| *on == target && *versus == by)
                    .map(|(.., save)| *save)
            })
            .flatten();
        self.state.applied.push(Applied {
            target,
            by,
            effect,
            until,
            spell: self.spell.map_or(u16::MAX, |cast| cast.row),
            id,
            at,
            save,
            laid: layer.is_some(),
        });
    }

    /// A modifier effect, or one per damage type set in `types`
    /// (`DAMAGE_TYPE_*` bits: bit `n` is damage type row `n`).
    pub(super) fn modifier(&mut self, modifies: Modifies, amount: i32, of: u8) -> Value {
        let amount = amount.clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16;
        self.effect_value(Effect::Modifier {
            modifies,
            amount,
            of,
        })
    }

    fn by_types(&mut self, modifies: Modifies, amount: i32, types: i32) -> Value {
        let amount = amount.clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16;
        let parts: Vec<Effect> = (0..crate::combat::sheet::DAMAGE_TYPES as u8)
            .filter(|row| types & (1 << row) != 0)
            .map(|of| Effect::Modifier {
                modifies,
                amount,
                of,
            })
            .collect();
        self.effect_value(Effect::Linked(parts))
    }

    /// The lasting effect a value names (`GetFirstEffect`'s), if on.
    fn slot(&self, args: &[Value], at: usize) -> Option<(ObjectId, Lasting)> {
        let Some(Effect::Slot { owner, id, part }) = self.effect_arg(args, at) else {
            return None;
        };
        let character = self.character(owner)?;
        // Its poison, as an effect of its poisoner's.
        if id == POISON_ID {
            return character.poisoned.map(|by| {
                let poison = Lasting {
                    modifies: Modifies::Poison,
                    amount: 0,
                    of: 0,
                    until: u64::MAX,
                    spell: u16::MAX,
                    by: by.0,
                    id,
                    at: 0,
                    third: 0,
                    subtype: Default::default(),
                };
                (owner, poison)
            });
        }
        let lasting = character
            .lasting
            .into_iter()
            .flatten()
            .filter(|l| l.id == id)
            .nth(usize::from(part))?;
        Some((owner, lasting))
    }

    /// The effect at `at` in the walk over `owner`'s effects. Linked effects
    /// have one id, so its place among those before it with that id tells
    /// which of them it is.
    fn walked_effect(&mut self, owner: ObjectId, at: usize) -> Value {
        let walked = self
            .iterators
            .get(&(owner.0, walk::EFFECTS))
            .and_then(|(ids, _)| {
                let id = *ids.get(at)?;
                let part = ids[..at].iter().filter(|other| **other == id).count();
                Some((id.0, part as u8))
            });
        match walked {
            Some((id, part)) => self.effect_value(Effect::Slot { owner, id, part }),
            None => Value::Effect(Handle(0)),
        }
    }

    /// Whether `thing` is of a type in `filter` (`OBJECT_TYPE_*` bits; a
    /// player a creature).
    fn of_type(&self, thing: &Thing, filter: i32) -> bool {
        let kind = thing.kind.unwrap_or(ObjectKind::Creature);
        self.library
            .object_types
            .get(&kind)
            .is_some_and(|bits| bits & filter != 0)
    }

    /// Starts `caller`'s walk of `kind` over `objects`: the first of them.
    fn first(&mut self, caller: ObjectId, kind: u8, objects: Vec<ObjectId>) -> Value {
        let first = objects.first().copied();
        self.iterators.insert((caller.0, kind), (objects, 1));
        maybe(first)
    }

    /// The next of `caller`'s walk of `kind`.
    fn next(&mut self, caller: ObjectId, kind: u8) -> Value {
        let Some((objects, at)) = self.iterators.get_mut(&(caller.0, kind)) else {
            return maybe(None);
        };
        let next = objects.get(*at).copied();
        *at += 1;
        maybe(next)
    }

    /// `attacker`'s touch attack on `target` (`TouchAttackMelee`,
    /// `TouchAttackRanged`): a d20 plus its base attack bonus, what runs on
    /// it, and its STR modifier (DEX when `ranged`), against the target's
    /// defence [verify: KOTOR's touch defence may leave armour out]. A 1
    /// misses and a 20 is a critical hit. 0 for a miss, 1 for a hit, 2 for a
    /// critical hit; 0 when either is no creature.
    fn touch_attack(&mut self, attacker: ObjectId, target: ObjectId, ranged: bool) -> i32 {
        use crate::combat::sheet::Ability;
        let (Some(by), Some(on)) = (self.character(attacker), self.character(target)) else {
            return 0;
        };
        let ability = if ranged {
            Ability::Dexterity
        } else {
            Ability::Strength
        };
        let bonus =
            i32::from(by.sheet.bab) + i32::from(by.sheet.attack) + by.sheet.modifier(ability);
        let defence = on.sheet.defence();
        let d20 = self.rng.below(self.book.interaction.checks.die) as i32 + 1;
        match d20 {
            1 => 0,
            20 => 2,
            _ => i32::from(d20 + bonus >= defence),
        }
    }

    /// Lets a `GetNextObjectInShape` of `caller` go on from its
    /// `GetFirstObjectInArea`, when it has begun no shape since. KOTOR keeps
    /// one place in the area's list of objects for the two routines, so the
    /// search takes up the things in its own shape after the last one that the
    /// area gave. TSL's repaired protocol droids blow up with such a loop: it
    /// begins with the area and goes on with a sphere round the droid.
    fn shape_from_area(&mut self, args: &[Value], caller: ObjectId) {
        if self.iterators.contains_key(&(caller.0, walk::SHAPE)) {
            return;
        }
        let last = (self.iterators.get(&(caller.0, walk::AREA)))
            .and_then(|(objects, at)| objects.get(at.checked_sub(1)?).copied())
            .and_then(|id| self.view.thing(id));
        let Some(last) = last else {
            return;
        };
        let (shape, filter) = (self.shape(args, caller), int(args, 4));
        let things = (self.view.things.iter())
            .filter(|t| !t.away && self.of_type(t, filter))
            .filter(|t| super::shapes::x_order(last, t).is_lt());
        let rest = shape.of(things);
        self.iterators.insert((caller.0, walk::SHAPE), (rest, 0));
    }

    /// The shape that `args` of `GetFirstObjectInShape` or
    /// `GetNextObjectInShape` name.
    fn shape(&self, args: &[Value], caller: ObjectId) -> Shape<'_> {
        let at = self.place(args, 2).map_or([0.0; 3], |(at, _)| at);
        Shape::new(
            self.library,
            int(args, 0),
            float(args, 1),
            at,
            (self.position(caller).unwrap_or(at), vector(args, 5)),
            self.book,
        )
    }

    /// The things within a `SHAPE_*` of `size` (metres) at `at`, nearest
    /// first: a sphere, a cube (half its side), a cylinder (across the
    /// floor), or a cone from `origin` toward `at` (within `size` of its
    /// axis, in front). Line of sight is not tested yet.
    fn in_shape(
        &self,
        shape: i32,
        size: f32,
        at: [f32; 3],
        origin: [f32; 3],
        filter: i32,
    ) -> Vec<ObjectId> {
        let named = |name: &str| self.library.constant(name) == Some(shape);
        let inside = |p: [f32; 3]| {
            let d: [f32; 3] = std::array::from_fn(|i| p[i] - at[i]);
            if named("SHAPE_SPHERE") {
                distance(p, at) <= size
            } else if named("SHAPE_CUBE") {
                d.iter().all(|v| v.abs() <= size)
            } else if named("SHAPE_SPELLCYLINDER") {
                flat(p, at) <= size
            } else {
                // A cone: along the axis from the origin, within `size` of it.
                let axis: [f32; 3] = std::array::from_fn(|i| at[i] - origin[i]);
                let to: [f32; 3] = std::array::from_fn(|i| p[i] - origin[i]);
                let length = (axis[0] * axis[0] + axis[1] * axis[1]).sqrt().fmax(0.01);
                let along = (to[0] * axis[0] + to[1] * axis[1]) / length;
                let flat_len = flat(p, origin);
                let across = (flat_len * flat_len - along * along).fmax(0.0).sqrt();
                along >= 0.0 && along <= length + size && across <= size
            }
        };
        let found = self
            .view
            .things
            .iter()
            .filter(|thing| self.of_type(thing, filter) && inside(thing.position))
            .map(|thing| (distance(thing.position, at), thing.id))
            .collect();
        nearest_first(found).collect()
    }

    /// `speaker` says `text` at `volume`: each listener within reach whose
    /// pattern fits hears it, its dialogue hook run with the pattern's
    /// number (`GetListenPatternNumber`) and the speaker
    /// (`GetLastSpeaker`). A creature with senses hears only within its
    /// hearing (its `ranges.2da` `secondaryrange`), as K1's exe hears a
    /// line only from one its perception has heard: a companion's
    /// silent shout in a fight no longer calls the Star Forge's light Jedi,
    /// 80 m off, away from the scene they stand in.
    fn speak(&mut self, speaker: ObjectId, text: &str, volume: i32) {
        let Some(from) = self.position(speaker) else {
            return;
        };
        let reach = volume_reach_with_rules(self.library, volume, self.book);
        let listeners: Vec<(ObjectId, i32)> = self
            .state
            .listening
            .iter()
            .filter(|id| **id != speaker.0)
            .filter_map(|id| {
                let thing = self.view.thing(ObjectId(*id))?;
                let alive = thing.hp.is_none_or(|(hp, _)| hp > 0);
                let hearing = thing
                    .facts
                    .as_ref()
                    .and_then(|facts| facts.senses)
                    .filter(|_| thing.character.is_some())
                    .map_or(f32::MAX, |senses| senses.hearing);
                let near = distance(thing.position, from) <= reach.fmin(hearing);
                let number = self
                    .state
                    .patterns
                    .get(id)?
                    .iter()
                    .find(|(pattern, _)| heard(pattern, text))?
                    .1;
                (alive && near).then_some((thing.id, number))
            })
            .collect();
        for (listener, number) in listeners {
            if let Some(script) = self.view.hook(listener, Hook::Dialogue) {
                self.state
                    .last
                    .insert((listener.0, last::SPEAKER), speaker.0);
                let mut pending = Pending::new(&script, listener);
                pending.entering = Some(speaker);
                pending.number = number;
                // Answering a heard line is the listener's own AI. K1's
                // companions answer their party's combat shouts
                // ("GEN_I_WAS_ATTACKED") through `k_ai_master`, which queues
                // an attack. That attack took a guest's companion out of
                // its player's hands for the rest of the round.
                pending.ai = true;
                self.state.pending.push_back(pending);
            }
        }
    }

    /// The visuals put at a place that `gone`, destroyed with no delay, was
    /// to carry (`ApplyEffectAtLocation` by a character) go to the party's
    /// leader, as one from a trigger does: `gone` leaves the world before
    /// the next step's pipeline would show them (Peragus' floating mine
    /// sets off its blast, then destroys itself).
    fn carry_off(&mut self, gone: ObjectId) {
        let Some(leader) = self.view.party.first().copied().filter(|l| *l != gone) else {
            return;
        };
        for applied in &mut self.state.applied {
            let visual =
                (applied.effect.leaves().iter()).all(|leaf| matches!(leaf, Effect::Visual { .. }));
            if applied.target == gone && applied.at.is_some() && visual {
                applied.target = leader;
            }
        }
    }

    /// Changes the area's sound as this step's scripts leave it, and
    /// answers `then` of it.
    fn area_sound<T>(&mut self, change: impl FnOnce(&mut crate::snapshot::AreaSound) -> T) -> T {
        let mut sound =
            (self.out.area_sound.take()).unwrap_or_else(|| self.view.area_sound.clone());
        let answer = change(&mut sound);
        self.out.area_sound = Some(sound);
        answer
    }

    /// Where `id` stands: one made this step where it was made, as the
    /// executables make an object at once (`tr_sion` makes Darth Sion and has
    /// him start his talk from there, 18 m from the Exile).
    pub(super) fn position(&self, id: ObjectId) -> Option<[f32; 3]> {
        self.view
            .thing(id)
            .map(Thing::feet)
            .or_else(|| {
                self.out
                    .made
                    .iter()
                    .find(|made| made.id == id)
                    .map(|made| made.at)
            })
            .or_else(|| self.lying(id).map(|lying| lying.at))
    }

    /// Where item `id` lies on this area's floor, if it does.
    fn lying(&self, id: ObjectId) -> Option<inventory::Lying> {
        self.state.lying(&self.view.module.name, id)
    }

    fn between(
        &self,
        a: ObjectId,
        b: ObjectId,
        measure: fn([f32; 3], [f32; 3]) -> f32,
    ) -> Option<f32> {
        if let (Some(pa), Some(pb)) = (self.position(a), self.position(b)) {
            return Some(measure(pa, pb));
        }
        // Seam 3 (`PR 4.1b` / `M4-3`): in `MultiCell` mode, compute accurate frame-converted
        // distance across active cells via frozen Step 1 `UniversePartyView` (never 0.0/-1.0).
        let pv = self.view.party_view?;
        let ea = pv.entities.get(&crate::SimId(a.0))?;
        let eb = pv.entities.get(&crate::SimId(b.0))?;
        let pa = [
            ea.root_pos_units[0] * collision::UNIT,
            ea.root_pos_units[1] * collision::UNIT,
            ea.root_pos_units[2] * collision::UNIT,
        ];
        let pb = [
            eb.root_pos_units[0] * collision::UNIT,
            eb.root_pos_units[1] * collision::UNIT,
            eb.root_pos_units[2] * collision::UNIT,
        ];
        Some(measure(pa, pb))
    }

    /// A location argument's place and facing.
    pub(super) fn place(&self, args: &[Value], at: usize) -> Option<([f32; 3], f32)> {
        self.state.location_at(handle(args, at))
    }

    /// `who`'s queue cleared (unless it is not commandable) and its fight
    /// over: a surrender's.
    fn stop(&mut self, who: ObjectId) {
        stop(self.state, self.out, self.view, who);
    }

    /// `ClearAllActions` on `who` (unless it is not commandable): its queue
    /// cleared, and what it plays stops too, even a clip that outlasts its
    /// queued time. A loop played on until stopped is kept
    /// (`Acting::outlives_a_clear`). A jump that a script gave it earlier in
    /// this step is called off (`Change::Jump`).
    pub(super) fn clear_all(&mut self, who: ObjectId) {
        if !self.state.uncommandable.contains(&who.0) {
            clear_queue(self.state, self.view, who);
            self.out.changes.retain(|change| {
                !matches!(change, Change::Jump { who: of, queued: true, .. } if *of == who)
            });
            self.out.changes.push(Change::Clear { who });
        }
    }

    /// Whether `who`'s queue holds an animation of `LONG_ANIMATION_MS` or
    /// more playing `animation` for `ms`, so that this later copy is
    /// dropped. KOTOR compares the clip and its speed; the queue keeps the
    /// time the speed gave, not the speed [verify], and whether KOTOR also
    /// drops a copy queued while that one plays, as here [verify].
    fn queued_long(&self, who: ObjectId, (animation, ms): (u16, u32)) -> bool {
        let same = Action::Animate { animation, ms };
        ms >= self.book.scripts.animations.long_ms
            && (self.state.actions.get(&who.0))
                .is_some_and(|queue| queue.iter().any(|queued| queued.action == same))
    }

    /// Appends `action` to `who`'s queue, unless it is not commandable.
    pub(super) fn queue(&mut self, who: ObjectId, action: Action) -> Value {
        if self.takes(who, &action) {
            self.state.queue(who, action);
        }
        Value::Int(0)
    }

    /// Whether `who` takes `action`: it is commandable, and the action is
    /// not a driven companion's own AI (`own_ai_on_driven`).
    fn takes(&self, who: ObjectId, action: &Action) -> bool {
        !self.state.uncommandable.contains(&who.0) && !self.own_ai_on_driven(who, action)
    }

    /// Whether `action` is a driven companion's own AI fighting or moving
    /// it, which is skipped: KOTOR's controlled character runs no AI, its
    /// seat plays it. That is an attack, a talent, a move or a weapon swap
    /// (the party AI's `GN_CheckRangedPreferred`) queued by a run
    /// of its own AI (`Event::ai`: its event hooks and what they execute,
    /// `k_def_*`'s `k_ai_master`). A story script (a conversation's, the
    /// module's, an area's or a trigger's, another object's) still steers
    /// it.
    fn own_ai_on_driven(&self, who: ObjectId, action: &Action) -> bool {
        let driven = self
            .view
            .thing(who)
            .is_some_and(|thing| thing.character.is_some_and(|c| c.driver.is_some()));
        let fights = matches!(
            action,
            Action::Attack { .. }
                | Action::Talent { .. }
                | Action::Move { .. }
                | Action::SwitchWeapons
        );
        driven && fights && self.event.ai == Some(who)
    }

    /// Whether a talent that `who`'s own AI queues is left to the engine's
    /// chooser (`combat::choose`) and dropped. Only a talent that `who`'s
    /// own AI run queues can be dropped. A talent that another script
    /// queues, such as a conversation's, is kept. A droid's own weapon
    /// (`spells::droid_weapon`), custom enemy-only powers (`Menu::None`),
    /// custom mod item-spells (`items::use_of(row).is_none()`), and any other
    /// row the chooser cannot classify or cast are kept for scripts so they are
    /// never silently dropped.
    ///
    /// The engine chooses a party member's Force powers, grenades and feat
    /// lines. So a handled Force power, item spell or feat line of a party
    /// member is dropped. This is true however the script made the talent,
    /// by name (`TalentSpell`) or by search (`GetCreatureTalentBest`). A
    /// party member's healing item (a medpac, or a repair kit for a droid)
    /// is kept, so the original script still decides when a hurt companion
    /// heals.
    ///
    /// The engine also chooses the Force powers, items and feat lines of
    /// every other creature. Such a handled talent of such a creature, its
    /// healing items too, is dropped when the script that began its AI run
    /// (`Event::ai_script`) is one of the games' generic combat scripts
    /// (`generic_combat_script`). A boss's own script is not in that list,
    /// so the boss still casts its set pieces.
    ///
    /// The chooser chooses only for a creature that fights someone
    /// (`world::minds`). So a creature outside the party keeps a Force power
    /// or an item that its AI uses on the creature itself (`on_itself`),
    /// such as a medpac, while it fights no one. K1 queues such a talent
    /// whatever the creature fights. The Jedi of the Endar Spire's duel,
    /// loaded at 1 hit point, picks a medpac every round and never attacks
    /// until the medpac is used.
    ///
    /// A feat is left to the chooser only when it belongs to one of the six
    /// feat lines the chooser picks (`FeatLine`), such as Flurry or Rapid
    /// Shot. A creature its scripts set to attack with its weapon only
    /// (`NPC_AISTYLE_MELEE_ATTACK`) keeps all of its scripted talents because
    /// it chooses nothing.
    ///
    /// While a conversation holds the world (`ScriptView::held`), every
    /// talent is kept. The engine's chooser chooses nothing in a held scene
    /// (`world::minds`), and K1 runs a creature's AI script in a cutscene's
    /// fight as it does anywhere else. So the fighters of a scripted duel,
    /// such as the Jedi and the Sith Apprentice on the Endar Spire, use the
    /// powers that their own AI script picks.
    fn leaves_talent_to_chooser(&self, who: ObjectId, talent: Use, on_itself: bool) -> bool {
        use crate::combat::bar::FeatLine;
        use crate::combat::{items, spells};
        if self.view.combat_ai_replaced || self.view.held {
            return false;
        }
        if self.event.ai != Some(who) {
            return false;
        }
        let attacks_only =
            self.state.party.ai_styles.get(&who.0) == Some(&super::party::NPC_AISTYLE_MELEE_ATTACK);
        if attacks_only {
            return false;
        }
        let party = self.character(who).is_some_and(|c| c.party);
        let fights_no_one = self.character(who).is_some_and(|c| c.target.is_none());
        let generic = || (self.event.ai_script.as_deref()).is_some_and(generic_combat_script);
        match talent {
            Use::Feat(row) => FeatLine::of(row).is_some() && (party || generic()),
            Use::Power(row) if spells::droid_weapon(row) => false,
            Use::Power(row) => {
                if !chooser_casts(self.library, row) {
                    return false;
                }
                if party {
                    !matches!(
                        items::use_of(row),
                        Some(items::Use::Heal { .. } | items::Use::Squad { .. })
                    )
                } else {
                    generic() && !(on_itself && fights_no_one)
                }
            }
        }
    }

    /// Writes one line to the choice log (`combat::choose::logging`) for a
    /// talent that a creature outside the party queues from its own AI
    /// event. The line names the creature's tag, the script that began the
    /// event (`Event::ai_script`), and the power's `spells.2da` row or the
    /// feat's `feat.2da` row. An item spell's line also names the item's
    /// use. The line says whether the talent was queued (`queued`) or left
    /// to the engine's chooser. The log only writes lines. It never changes
    /// what is queued.
    fn log_own_talent(&self, who: ObjectId, talent: Use, queued: bool) {
        use crate::combat::{choose, items};
        let party = self.character(who).is_some_and(|c| c.party);
        if !choose::logging() || party || self.event.ai != Some(who) {
            return;
        }
        let tag = self.instance(who).map_or("", |facts| facts.tag.as_str());
        let script = self.event.ai_script.as_deref().unwrap_or("");
        let what = match talent {
            Use::Power(row) => match items::use_of(row) {
                Some(used) => format!("item spell {row} ({used:?})"),
                None => format!("power {row}"),
            },
            Use::Feat(row) => format!("feat {row}"),
        };
        let fate = if queued {
            "queued"
        } else {
            "left to the chooser"
        };
        eprintln!(
            "talent {} ms {tag} from {script}: {what}, {fate}",
            self.view.now_ms
        );
    }

    /// Where one standing at `from` flees `threat` to, past `range` from it
    /// (adding arrival clearance so the mover ends outside `range`), and
    /// facing that way: straight away, else turned ever further from that
    /// (`rules::scripts::moves::away`'s steps), snapped onto the walkmesh if
    /// an edge lies near (`spot`), until a way leads outside `range`, else
    /// shorter or the farthest reachable step away; none when it is that far
    /// already or no way leads anywhere further. A creature that stands where
    /// no walk can begin has no way in any direction.
    fn away(&self, from: [f32; 3], threat: [f32; 3], range: f32) -> Option<([f32; 3], f32)> {
        let arrival_floor = self.book.scripts.moves.arrival_floor;
        let away = &self.book.scripts.moves.away;
        let here = flat(from, threat);
        if here >= range || !(self.view.leads)(None, from, from) {
            return None;
        }
        let goal = range + 2.0 * arrival_floor;
        let clear = range + arrival_floor;
        let ahead = crate::math::atan2_deg(from[1] - threat[1], from[0] - threat[0]);
        let turns = (0..away.turns)
            .map(|step: i32| (step + 1) / 2 * away.turn_step * if step % 2 == 0 { 1 } else { -1 });
        let candidate = |far: f32, turn: i32| {
            let yaw = ahead + turn as f32;
            let (sin, cos) = crate::math::sin_cos_deg(yaw);
            let raw = [threat[0] + cos * far, threat[1] + sin * far, from[2]];
            ((self.view.spot)(from, raw), yaw)
        };
        let escaped = turns
            .clone()
            .map(|turn| candidate(goal, turn))
            .find(|(at, _)| flat(*at, threat) >= clear && (self.view.leads)(None, from, *at));
        escaped.or_else(|| {
            [goal, goal / away.short_divisor]
                .into_iter()
                .filter(|far| *far > here)
                .flat_map(|far| turns.clone().map(move |turn| candidate(far, turn)))
                .find(|(at, _)| flat(*at, threat) > here && (self.view.leads)(None, from, *at))
        })
    }

    /// The weapon `who` has (worn in `slot` or carried) for `slot` whose
    /// blow deals the most on average, of the kind asked for (ranged or
    /// melee), else of the other: what it wears first, then the first
    /// carried; `None` when that is what it wears, or it has none. One it
    /// lacks the feats for (`passive::may_equip`, as the equip screen) is
    /// passed over: Brejik carries Bastila's lightsaber on Taris and
    /// fights with his own blade.
    fn most_damaging(&self, who: ObjectId, ranged: bool, slot: u8) -> Option<ObjectId> {
        let catalog = self.library.items();
        let feats = self.character(who).map(|c| c.feats);
        let worn = self.state.in_slot(who.0, slot);
        let carried = self
            .state
            .carried(items::holder(self.view, &self.state.party, who));
        let weapons: Vec<(ObjectId, crate::combat::Weapon)> = worn
            .into_iter()
            .chain(carried)
            .filter_map(|id| {
                let item = self.state.items.get(&id.0)?;
                let facts = self.state.item_facts(catalog, &item.template)?;
                let trained = feats
                    .is_none_or(|feats| crate::combat::passive::may_equip(&feats, &facts.needs));
                (facts.slots & 1 << slot != 0 && trained).then_some((id, facts.weapon?))
            })
            .collect();
        let kind = |wanted: bool| {
            weapons
                .iter()
                .filter(|(_, weapon)| weapon.delivery.ranged() == wanted)
                .fold(None, |best: Option<&(ObjectId, _)>, next| match best {
                    Some(best) if twice_average(&best.1) >= twice_average(&next.1) => Some(best),
                    _ => Some(next),
                })
        };
        let best = kind(ranged).or_else(|| kind(!ranged))?.0;
        (Some(best) != worn).then_some(best)
    }

    /// The armour `who` carries that `ActionEquipMostEffectiveArmor` puts
    /// on: of the most armour class (its base item's and its properties'
    /// in force), strictly more than the worn armour's (none worn: 0), the
    /// first of equals; one it may wear in the body slot.
    fn most_effective_armour(&self, who: ObjectId) -> Option<ObjectId> {
        use crate::inventory::slots;
        let catalog = self.library.items();
        let feats = self.character(who).map(|c| c.feats);
        let class = |id: ObjectId| {
            let item = self.state.items.get(&id.0)?;
            let facts = self.state.item_facts(catalog, &item.template)?;
            let armour = facts.armour?;
            Some((
                facts,
                i32::from(armour.defence) + i32::from(facts.gear.defence),
            ))
        };
        let worn = self.state.in_slot(who.0, slots::BODY);
        let bar = worn.and_then(&class).map_or(0, |(_, class)| class);
        self.state
            .carried(items::holder(self.view, &self.state.party, who))
            .into_iter()
            .filter_map(|id| {
                let (facts, class) = class(id)?;
                let wearable = facts.slots & 1 << slots::BODY != 0
                    && feats.is_none_or(|feats| {
                        crate::combat::passive::may_equip(&feats, &facts.needs)
                    });
                wearable.then_some((id, class))
            })
            .fold((bar, None), |(best, pick), (id, class)| {
                if class > best {
                    (class, Some(id))
                } else {
                    (best, pick)
                }
            })
            .1
    }

    fn call(&mut self, bound: Bound, caller: ObjectId, args: &[Value]) -> Value {
        use Bound::*;
        let view = self.view;
        let now = view.now_ms;
        let state = &mut *self.state;
        match bound {
            // A global the catalogue declares of its kind (`declared`): one
            // it lacks reads as nothing and never sets, as KOTOR's. A co-op
            // race's run keeps its own (`minigame::overlaid`, M10).
            GetGlobalNumber => {
                let name = text(args, 0);
                let own = super::minigame::overlaid(self, caller, |o| &o.numbers, name);
                Value::Int(
                    own.or_else(|| global(&self.state.numbers, name).copied())
                        .filter(|_| declared(view.module, name, Global::Number))
                        .unwrap_or(0),
                )
            }
            SetGlobalNumber => {
                // A number global holds a signed byte (-128 to +127, as
                // nwscript.nss says): a value past it keeps its low byte.
                let name = text(args, 0);
                if declared(view.module, name, Global::Number) {
                    let value = i32::from(int(args, 1) as i8);
                    if let Err(value) =
                        super::minigame::overlay(self, caller, |o| &mut o.numbers, name, value)
                    {
                        set_global(&mut self.state.numbers, name, value);
                        if self.view.party_view.is_some() {
                            self.out.campaign_intents.push(
                                sim_world::CampaignIntent::SetGlobalNumber {
                                    name: name.to_string(),
                                    value,
                                },
                            );
                        }
                    }
                } else {
                    self.trace(&format!("  {name}: not a number global (globalcat.2da)"));
                }
                Value::Int(0)
            }
            IncrementGlobalNumber | DecrementGlobalNumber => {
                // A sum past the byte fails (the game warns) and the global
                // keeps its value.
                let (name, by) = (text(args, 0), int(args, 1));
                let by = if bound == IncrementGlobalNumber {
                    by
                } else {
                    by.saturating_neg()
                };
                let own = super::minigame::overlaid(self, caller, |o| &o.numbers, name);
                let was = own
                    .or_else(|| global(&self.state.numbers, name).copied())
                    .unwrap_or(0);
                match was
                    .checked_add(by)
                    .filter(|sum| (-128..=127).contains(sum))
                    .filter(|_| declared(view.module, name, Global::Number))
                {
                    Some(sum) => {
                        if let Err(sum) =
                            super::minigame::overlay(self, caller, |o| &mut o.numbers, name, sum)
                        {
                            set_global(&mut self.state.numbers, name, sum);
                            if self.view.party_view.is_some() {
                                self.out.campaign_intents.push(
                                    sim_world::CampaignIntent::AddGlobalNumber {
                                        name: name.to_string(),
                                        delta: by,
                                    },
                                );
                            }
                        }
                    }
                    None => self.trace(&format!("  {name}: {was} {by:+} is out of range")),
                }
                Value::Int(0)
            }
            GetGlobalBoolean => {
                let name = text(args, 0);
                let own = super::minigame::overlaid(self, caller, |o| &o.booleans, name);
                truth(
                    own.or_else(|| global(&self.state.booleans, name).copied())
                        .filter(|_| declared(view.module, name, Global::Boolean))
                        .unwrap_or(false),
                )
            }
            SetGlobalBoolean => {
                let name = text(args, 0);
                if declared(view.module, name, Global::Boolean) {
                    let value = int(args, 1) != 0;
                    if let Err(value) =
                        super::minigame::overlay(self, caller, |o| &mut o.booleans, name, value)
                    {
                        set_global(&mut self.state.booleans, name, value);
                        if self.view.party_view.is_some() {
                            self.out.campaign_intents.push(
                                sim_world::CampaignIntent::SetGlobalBool {
                                    name: name.to_string(),
                                    value,
                                },
                            );
                        }
                    }
                } else {
                    self.trace(&format!("  {name}: not a boolean global (globalcat.2da)"));
                }
                Value::Int(0)
            }
            GetGlobalString => {
                let name = text(args, 0);
                let own = super::minigame::overlaid(self, caller, |o| &o.strings, name);
                string(
                    own.or_else(|| global(&self.state.strings, name).cloned())
                        .filter(|_| declared(view.module, name, Global::String))
                        .unwrap_or_else(String::new),
                )
            }
            SetGlobalString => {
                let name = text(args, 0);
                if declared(view.module, name, Global::String) {
                    let value = text(args, 1).to_string();
                    if let Err(value) =
                        super::minigame::overlay(self, caller, |o| &mut o.strings, name, value)
                    {
                        if self.view.party_view.is_some() {
                            self.out.campaign_intents.push(
                                sim_world::CampaignIntent::SetGlobalString {
                                    name: name.to_string(),
                                    value: value.clone(),
                                },
                            );
                        }
                        set_global(&mut self.state.strings, name, value);
                    }
                } else {
                    self.trace(&format!("  {name}: not a string global (globalcat.2da)"));
                }
                Value::Int(0)
            }
            GetGlobalLocation => match global(&state.places, text(args, 0))
                .filter(|_| declared(view.module, text(args, 0), Global::Location))
            {
                Some(&(at, yaw)) => Value::Location(state.location(at, yaw)),
                None => Value::Location(state.location([0.0; 3], 0.0)),
            },
            SetGlobalLocation => {
                let name = text(args, 0);
                match self.place(args, 1) {
                    Some(place) if declared(view.module, name, Global::Location) => {
                        set_global(&mut self.state.places, name, place);
                        self.state
                            .place_cells
                            .insert(name.to_ascii_lowercase(), self.view.cell_id);
                        if self.view.party_view.is_some() {
                            self.out.campaign_intents.push(
                                sim_world::CampaignIntent::SetGlobalLocation {
                                    name: name.to_string(),
                                    cell: self.view.cell_id,
                                    pos: place.0,
                                    facing: place.1,
                                },
                            );
                        }
                    }
                    _ => self.trace(&format!("  {name}: not a location global (globalcat.2da)")),
                }
                Value::Int(0)
            }
            // An object that is not (OBJECT_INVALID) keeps no locals: TSL's
            // executable's commands set nothing and read 0 when
            // `GetGameObject` finds none [verify in K1's].
            GetLocalBoolean | GetLocalNumber | SetLocalBoolean | SetLocalNumber
                if object(args, 0) == ObjectId::INVALID =>
            {
                Value::Int(0)
            }
            // A local boolean is a bit of the game's slots (`local_boolean`):
            // nothing kept past the last, which reads false. A true one reads
            // as its bit lies in its 32-bit word (`local_boolean_read`).
            GetLocalBoolean => Value::Int(local_with_rules(
                state,
                (&view.module.game, &self.view.module.name),
                object(args, 0),
                true,
                int(args, 1),
                self.book,
            )),
            // A local number is a byte in one of the game's slots
            // (`local_number`): read back unsigned, set only from -128 to
            // 127, nothing kept past the last slot.
            GetLocalNumber => Value::Int(local_with_rules(
                state,
                (&view.module.game, &self.view.module.name),
                object(args, 0),
                false,
                int(args, 1),
                self.book,
            )),
            SetLocalNumber => {
                let key = (
                    local_owner(&self.view.module.name, object(args, 0)),
                    1,
                    int(args, 1),
                );
                let value = int(args, 2);
                if (-128..=127).contains(&value)
                    && let Some(byte) = local_number_with_rules(
                        &self.view.module.game,
                        int(args, 1),
                        value,
                        self.book,
                    )
                {
                    state.locals.insert(key, byte);
                }
                Value::Int(0)
            }
            SetLocalBoolean => {
                let key = (
                    local_owner(&self.view.module.name, object(args, 0)),
                    0,
                    int(args, 1),
                );
                let index = int(args, 1);
                if local_boolean_with_rules(&view.module.game, index, self.book) {
                    self.state.locals.insert(key, i32::from(int(args, 2) != 0));
                }
                Value::Int(0)
            }
            // No tag is the main character's (its creature has none): reone's
            // `GetObjectByTag`; Trask's walk to the main character at the Endar
            // Spire's start went to an untagged object elsewhere.
            GetObjectByTag if text(args, 0).is_empty() => Value::Object(
                self.main_characters()
                    .first()
                    .copied()
                    .unwrap_or(ObjectId::INVALID),
            ),
            GetObjectByTag => Value::Object(self.by_tag(text(args, 0), int(args, 1), None)),
            GetWaypointByTag => {
                Value::Object(self.by_tag(text(args, 0), 0, Some(ObjectKind::Waypoint)))
            }
            GetNearestObjectByTag => {
                Value::Object(self.nearest_by_tag(text(args, 0), object(args, 1), int(args, 2)))
            }
            // The tag as the games keep it: lowercased as each object loads
            // (both exes' loaders lower an item's, creature's, door's,
            // placeable's, waypoint's, sound's, store's, encounter's and
            // area's `Tag`), but a trigger's as its data writes it (TSL's
            // `LoadTrigger` keeps it). Scripts compare it without case
            // (`script_ncs::vm`).
            GetTag => {
                let id = object(args, 0);
                match state.items.get(&id.0) {
                    // The area's own (its ARE's `Tag`).
                    _ if id == AREA => string(view.module.area_tag.clone()),
                    Some(item) => string(
                        state
                            .item_facts(self.library.items(), &item.template)
                            .map_or_else(String::new, |facts| facts.tag.clone()),
                    ),
                    None => string(self.instance(id).map_or("", |facts| match facts.kind {
                        ObjectKind::Trigger => facts.written_tag(),
                        _ => facts.tag.as_str(),
                    })),
                }
            }
            GetIsObjectValid => {
                let id = object(args, 0);
                truth(
                    id == MODULE
                        || id == AREA
                        || sim_core::id_space::is_area_object_id(id.0)
                        || state.items.contains_key(&id.0)
                        || self.exists(id)
                        || view
                            .party_view
                            .is_some_and(|pv| pv.entities.contains_key(&crate::SimId(id.0))),
                )
            }
            // `GetFirstPC` / `GetNextPC` walk every seat's main character followed
            // by the party companions (`pcs`). Area scripts such as Dxun's
            // Mandalorian battle circle iterate the party with `GetNextPC()` to
            // bench and warp companions before a solo duel begins.
            GetFirstPC => self.first(caller, walk::MAIN_CHARACTERS, self.pcs()),
            GetNextPC => self.next(caller, walk::MAIN_CHARACTERS),
            // The first seat's main character leads, or the companion made leader
            // (`SetPartyLeader`, `Action::SetLeader`), which the first seat
            // then moves (`world::lent`); in a script a guest's act raised,
            // the companion it drives (`Event::leads`).
            GetPartyLeader => maybe(self.party().first().copied()),
            GetIsPartyLeader => truth(self.party().first() == Some(&object(args, 0))),
            GetIsPlayerMadeCharacter => truth(
                view.party.contains(&object(args, 0)) || view.co_pc(object(args, 0)).is_some(),
            ),
            // A seat's commands act at once and are never queued (C14): no
            // one has a user's actions waiting.
            GetUserActionsPending => Value::Int(0),
            ObjectToString => string(format!("{:x}", object(args, 0).0)),
            // In a power's or an item's impact in a multi-PC session, a loop
            // over the party also comes to the guests' characters
            // (`party_walk`).
            GetPartyMemberByIndex => {
                let walked = self.walk.as_mut().and_then(|walk| walk.answer.take());
                Value::Object(walked.unwrap_or_else(|| {
                    usize::try_from(int(args, 0))
                        .ok()
                        .and_then(|at| self.party().get(at).copied())
                        .unwrap_or(ObjectId::INVALID)
                }))
            }
            // True for a main character. It is also true for a character a
            // player controls, which is the companion leading (T3-M4 at the
            // Sith base's door) or the companion a guest drives. This is
            // wider than `GetFirstPC`, which names main characters only.
            GetIsPC => truth(self.is_pc(object(args, 0))),
            GetModule => Value::Object(MODULE),
            // K1 answers with the module's name as the IFO writes it
            // (`Mod_Name`). TSL answers with the module's file name, the
            // name the module was loaded by. In TSL's own modules the two
            // are usually the same (101PER's IFO reads "101PER"), so mostly
            // a mod tells them apart. Edge of Darkness's 091EBO reuses
            // 003EBO's IFO, so its `Mod_Name` reads "003EBO", and companion
            // scripts that check for 003EBO then ask for a conversation the
            // module lacks. kjk keeps the file name in lower case. That
            // makes no difference to a comparison, because NWScript
            // compares strings without regard to case.
            GetModuleName => string(if view.module.game == TSL {
                view.module.name.as_str()
            } else {
                view.module.title.as_str()
            }),
            GetTimeHour | GetTimeMinute | GetTimeSecond | GetTimeMillisecond => {
                Value::Int(clock(view.now_ms, view.module.minutes_per_hour, bound))
            }
            // With its death screen (the default, which K1's older calls
            // take) the game is lost: the turret's hull, the krayt dragon.
            // Without it the game is over and the players go to the main
            // menu: K1's ending once its credits started, Manaan's sentence.
            EndGame => {
                if int(args, 0) != 0 || !self.state.credits_started {
                    self.out.lost = true;
                    Value::Int(0)
                } else {
                    self.tell(None, Notice::Show(Screen::End))
                }
            }
            // The credits roll on each player's screen; the game the scripts
            // end under them (`EndGame` once credits roll) is over for a
            // player when its own have rolled.
            StartCreditSequence => {
                self.state.credits_started = true;
                self.tell(None, Notice::Show(Screen::Credits))
            }
            IsCreditSequenceInProgress => truth(false),
            // A player's character has no name yet (no character creation).
            GetName => {
                let id = object(args, 0);
                let name = match id {
                    MODULE => Some(view.module.title.clone()),
                    AREA => Some(view.module.area_title.clone()),
                    _ => match state.items.get(&id.0) {
                        Some(item) => state
                            .item_facts(self.library.items(), &item.template)
                            .and_then(|facts| self.library.text(facts.name)),
                        None => self
                            .instance(id)
                            .map(|data| data.name.clone())
                            .or_else(|| self.persona(id).map(|persona| persona.name.clone())),
                    },
                };
                string(name.unwrap_or_else(String::new))
            }
            GetObjectPersonalSpace => Value::Float(
                self.instance(object(args, 0))
                    .map_or(0.0, |data| data.personal_space),
            ),
            RemoveHeartbeat => {
                state.heartless.insert(object(args, 0).0);
                Value::Int(0)
            }
            GetStringByStrRef => string(
                u32::try_from(int(args, 0))
                    .ok()
                    .and_then(|strref| self.library.text(strref))
                    .unwrap_or_else(String::new),
            ),
            // Scripts act only on their own cell, so its area is always `AREA`,
            // the id that the area's own scripts, hooks and events use.
            GetArea => Value::Object(AREA),
            GetObjectType if state.items.contains_key(&object(args, 0).0) => {
                Value::Int(self.library.item_type)
            }
            GetObjectType => {
                let kind = view
                    .thing(object(args, 0))
                    .map(|thing| thing.kind.unwrap_or(ObjectKind::Creature));
                Value::Int(
                    kind.and_then(|kind| self.library.object_types.get(&kind).copied())
                        .unwrap_or(0),
                )
            }
            // No object is dead, as in the Aurora engine (NWN Lexicon): a
            // body faded, its creature gone, still counts (Korriban's
            // tomb opens on Yuthura's death only if Uthar's, long faded,
            // is dead).
            GetIsDead => {
                let id = object(args, 0);
                let is_dead = match view.thing(id) {
                    Some(thing) => thing.hp.is_some_and(|(now, _)| now <= 0),
                    None => match view
                        .party_view
                        .and_then(|pv| pv.entities.get(&crate::SimId(id.0)))
                    {
                        Some(entry) => !entry.alive,
                        None => true,
                    },
                };
                truth(is_dead)
            }
            GetIsOpen => truth(
                view.thing(object(args, 0))
                    .and_then(|thing| thing.open)
                    .is_some_and(|open| open != 0),
            ),
            GetLocked => truth(self.out.locked(view, object(args, 0)).unwrap_or(false)),
            SetLocked => {
                let (door, locked) = (object(args, 0), int(args, 1) != 0);
                let spared = locked
                    && self.instance(door).is_some_and(|facts| {
                        facts
                            .spared_locks
                            .iter()
                            .any(|script| script.eq_ignore_ascii_case(self.script))
                    });
                if !spared {
                    self.out.changes.push(Change::Lock { door, locked });
                }
                Value::Int(0)
            }
            SetMapPinEnabled => {
                self.out.changes.push(Change::MapPin {
                    pin: object(args, 0),
                    enabled: int(args, 1) != 0,
                });
                Value::Int(0)
            }
            // The party's map, whoever it is for: every seat shares it.
            ExploreAreaForPlayer => {
                self.out
                    .changes
                    .push(Change::Reveal(crate::fog::Reveal::All));
                Value::Int(0)
            }
            // A grid radius round a point; none (the default, -1) the whole.
            RevealMap => {
                let ([x, y, _], radius) = (vector(args, 0), int(args, 1));
                self.out
                    .changes
                    .push(Change::Reveal(match u32::try_from(radius) {
                        Ok(radius) => crate::fog::Reveal::Around { at: [x, y], radius },
                        Err(_) => crate::fog::Reveal::All,
                    }));
                Value::Int(0)
            }
            GetPosition => Value::Vector(self.position(object(args, 0)).unwrap_or([0.0; 3])),
            GetFacing => Value::Float(
                view.thing(object(args, 0))
                    .map(|thing| thing.yaw)
                    .or_else(|| self.lying(object(args, 0)).map(|lying| lying.yaw))
                    .unwrap_or(0.0),
            ),
            GetLocation => {
                // A minigame's thing stands where its course has it.
                let id = object(args, 0);
                let place = view
                    .thing(id)
                    .map(|t| (t.feet(), t.yaw))
                    .or_else(|| {
                        let lying = state.lying(&view.module.name, id)?;
                        Some((lying.at, lying.yaw))
                    })
                    .or_else(|| view.minigame_place(id).map(|at| (at, 0.0)));
                let (at, yaw) = place.unwrap_or(([0.0; 3], 0.0));
                Value::Location(state.location(at, yaw))
            }
            Location => Value::Location(state.location(vector(args, 0), float(args, 1))),
            GetPositionFromLocation => {
                Value::Vector(self.place(args, 0).map_or([0.0; 3], |(at, _)| at))
            }
            GetFacingFromLocation => Value::Float(self.place(args, 0).map_or(0.0, |(_, yaw)| yaw)),
            GetDistanceBetween => Value::Float(
                self.between(object(args, 0), object(args, 1), distance)
                    .unwrap_or(0.0),
            ),
            GetDistanceToObject => Value::Float(
                self.between(object(args, 0), caller, distance)
                    .unwrap_or(-1.0),
            ),
            GetDistanceBetween2D => Value::Float(
                self.between(object(args, 0), object(args, 1), flat)
                    .unwrap_or(0.0),
            ),
            GetDistanceToObject2D => {
                Value::Float(self.between(object(args, 0), caller, flat).unwrap_or(-1.0))
            }
            GetDistanceBetweenLocations | GetDistanceBetweenLocations2D => {
                let measure = match bound {
                    GetDistanceBetweenLocations => distance,
                    _ => flat,
                };
                let (a, b) = (self.place(args, 0), self.place(args, 1));
                Value::Float(a.zip(b).map_or(0.0, |((a, _), (b, _))| measure(a, b)))
            }
            GetCurrentHitPoints | GetMaxHitPoints => {
                // A creature's fighter's; a door's or placeable's, its data's.
                let id = object(args, 0);
                let hp = view
                    .thing(id)
                    .and_then(|thing| thing.hp)
                    .or_else(|| self.instance(id).and_then(|facts| facts.hit_points));
                Value::Int(hp.map_or(0, |(now, most)| {
                    if bound == GetCurrentHitPoints {
                        now
                    } else {
                        most
                    }
                }))
            }
            // The module's acquire hook's item rides as its event's
            // entering one, as does a clicked trigger's clicker.
            // An encounter's last to come in, whatever its event
            // (`LastEntered`).
            GetEnteringObject if crate::spawner::of(view, caller).is_some() => maybe(
                state
                    .encounters
                    .get(&caller.0)
                    .and_then(|spawn| spawn.last_entered)
                    .map(ObjectId),
            ),
            // The module's acquire hook asked who came by it: the item's
            // possessor, as TSL's own acquire scripts read it
            // (`GetEnteringObject() == GetFirstPC()`: 402DXN's k_check_item
            // for the zakkeg's ear, 404DXN's k_get_item), K1's asking for the
            // item itself by `GetModuleItemAcquired` [verify in the exe].
            GetEnteringObject
                if caller == crate::script::MODULE
                    && let Some(item) = self.event.entering
                    && state.items.contains_key(&item.0) =>
            {
                Value::Object(possessor(state, view, item))
            }
            GetEnteringObject => maybe(self.event.entering.or_else(|| {
                state
                    .last
                    .get(&(caller.0, last::ENTERED))
                    .copied()
                    .map(ObjectId)
            })),
            GetExitingObject => maybe(self.event.entering.or_else(|| {
                state
                    .last
                    .get(&(caller.0, last::EXITED))
                    .copied()
                    .map(ObjectId)
            })),
            GetClickingObject => maybe(self.event.entering.or_else(|| {
                state
                    .last
                    .get(&(caller.0, last::CLICKED))
                    .copied()
                    .map(ObjectId)
            })),
            GetModuleItemAcquired | GetModuleItemLost => maybe(self.event.entering),
            GetLastOpenedBy | GetLastUsedBy | GetLastClosedBy | GetLastDisturbed
            | GetLastKiller | GetLastDamager | GetLastAttacker | GetLastUnlocked
            | GetLastLocked => {
                let kind = match bound {
                    GetLastOpenedBy => last::OPENED,
                    GetLastUnlocked => last::UNLOCKED,
                    GetLastLocked => last::LOCKED,
                    GetLastUsedBy => last::USED,
                    GetLastClosedBy => last::CLOSED,
                    GetLastDisturbed => last::DISTURBED,
                    GetLastKiller => last::KILLER,
                    GetLastAttacker => last::ATTACKER,
                    _ => last::DAMAGER,
                };
                // `GetLastAttacker` and `GetLastDamager` name the object;
                // the others ask of the caller.
                let of = match args.first() {
                    Some(Value::Object(id)) => *id,
                    _ => caller,
                };
                maybe(state.last.get(&(of.0, kind)).copied().map(ObjectId))
            }
            GetLastPerceived => maybe(
                state
                    .last
                    .get(&(caller.0, last::PERCEIVED))
                    .copied()
                    .map(ObjectId),
            ),
            GetLastPerceptionSeen
            | GetLastPerceptionVanished
            | GetLastPerceptionHeard
            | GetLastPerceptionInaudible => {
                let kind = match bound {
                    GetLastPerceptionSeen => perception::SEEN,
                    GetLastPerceptionVanished => perception::VANISHED,
                    GetLastPerceptionHeard => perception::HEARD,
                    _ => perception::INAUDIBLE,
                };
                let last = state.last.get(&(caller.0, last::PERCEPTION));
                truth(last == Some(&u32::from(kind)))
            }
            GetObjectSeen | GetObjectHeard => {
                let target = object(args, 0).0;
                truth(state.perceived.get(&object(args, 1).0).is_some_and(|p| {
                    if bound == GetObjectSeen {
                        p.seen.contains(&target)
                    } else {
                        p.heard.contains(&target)
                    }
                }))
            }
            GetAttackTarget | GetAttemptedAttackTarget => {
                let who = if bound == GetAttackTarget {
                    object(args, 0)
                } else {
                    caller
                };
                maybe(self.character(who).and_then(|c| c.target))
            }
            GetNearestCreature => Value::Object(self.nearest_creature(args)),
            // In combat, fake combat (`SetFakeCombatState`) too unless TSL's
            // second argument asks for real combat only. An attack it has
            // queued counts already (reone's `AttackObjectAction::onQueued`),
            // before it reaches its target: Kashyyyk's mykal, whose
            // heartbeat wanders it off while out of combat.
            GetIsInCombat => {
                let who = object(args, 0);
                let only_real = args.len() > 1 && int(args, 1) != 0;
                let attacking = (self.state.actions.get(&who.0)).is_some_and(|queue| {
                    (queue.iter()).any(|queued| {
                        matches!(queued.action, Action::Attack { passive: false, .. })
                    })
                });
                truth(
                    attacking
                        || self.view.embattled.contains(&who)
                        || self
                            .character(who)
                            .is_some_and(|c| c.in_combat && !(only_real && c.fake_combat)),
                )
            }
            ActionAttack => {
                let target = object(args, 0);
                if target == ObjectId::INVALID {
                    Value::Int(0)
                } else {
                    let passive = int(args, 1) != 0;
                    self.queue(caller, Action::Attack { target, passive })
                }
            }
            GetIsEnemy | GetIsFriend | GetIsNeutral => {
                let wanted = match bound {
                    GetIsEnemy => Regard::Enemy,
                    GetIsFriend => Regard::Friend,
                    _ => Regard::Neutral,
                };
                truth(self.regard(object(args, 1), object(args, 0)) == Some(wanted))
            }
            // How the source's faction regards the target's, from 0 to 100.
            // A door or a placeable has a faction too, and it is read the
            // way `AdjustReputation` reads it. The K1 Community Patch reads
            // the standing of the Sand People's faction placeable to set it
            // to exactly 0 or 50. The answer is −1 when either object has
            // no faction.
            GetReputation => {
                let (source, target) =
                    (self.faction(object(args, 0)), self.faction(object(args, 1)));
                let repute = view.module.repute.with(&self.state.reputation);
                Value::Int(
                    source
                        .zip(target)
                        .map_or(-1, |(source, target)| i32::from(repute.of(source, target))),
                )
            }
            // How the target's faction comes to regard the source's
            // (`module::adjust`, held to the scale as it is kept): Tatooine's
            // Sand People made peaceable by one in their robes, hostile
            // again without. The target is a character; a dead character
            // as the source changes nothing.
            AdjustReputation => {
                let (target, source) = (object(args, 0), object(args, 1));
                let dead_source = view
                    .thing(source)
                    .is_some_and(|thing| thing.character.is_some() && thing.dead());
                if let (Some(target), Some(source), false) = (
                    self.out.faction(view, target),
                    self.faction(source),
                    dead_source,
                ) {
                    crate::module::adjust(
                        &view.module.repute,
                        std::sync::Arc::make_mut(&mut self.state.reputation),
                        target,
                        source,
                        int(args, 2),
                    );
                }
                Value::Int(0)
            }
            GetStandardFaction => Value::Int(self.faction(object(args, 0)).map_or(-1, i32::from)),
            // Whether two are of one faction (both characters).
            GetFactionEqual => {
                let (first, second) =
                    (self.faction(object(args, 0)), self.faction(object(args, 1)));
                truth(first.is_some() && first == second)
            }
            // How the source's faction regards the target (its members are
            // one faction here, so its average is the faction's); −1 unless
            // both are characters.
            GetFactionAverageReputation => {
                let repute = view.module.repute.with(&self.state.reputation);
                let (source, target) =
                    (self.faction(object(args, 0)), self.faction(object(args, 1)));
                Value::Int(
                    source
                        .zip(target)
                        .map_or(-1, |(source, target)| i32::from(repute.of(source, target))),
                )
            }
            // The characters of the object's faction whose being a player's
            // own character equals `bPCOnly` (TRUE: the players alone; FALSE:
            // everyone else; any other value: no one), the dead too, as
            // `CSWSFaction::GetFactionMember` walks them; one walk a faction,
            // whoever calls (the executables keep the place on the faction).
            GetFirstFactionMember => {
                let Some(faction) = self.character(object(args, 0)).map(|c| c.faction) else {
                    return maybe(None);
                };
                let pcs_only = args.get(1).map_or(1, |_| int(args, 1));
                let members = view
                    .things
                    .iter()
                    .filter(|thing| thing.character.is_some_and(|c| c.faction == faction))
                    .filter(|thing| i32::from(thing.kind.is_none()) == pcs_only)
                    .map(|thing| thing.id)
                    .collect();
                self.first(ObjectId(u32::from(faction)), walk::FACTION, members)
            }
            GetNextFactionMember => match self.character(object(args, 0)) {
                Some(c) => self.next(ObjectId(u32::from(c.faction)), walk::FACTION),
                None => maybe(None),
            },
            // The first creature joins the second's faction; neither may be
            // a main character (`ChangeFaction` sets nothing then).
            // Either may have been made earlier in the step, and the second's
            // faction is the one this step's scripts have left it so far.
            ChangeFaction => {
                let (who, to) = (object(args, 0), object(args, 1));
                let own = |id| view.thing(id).is_some_and(|thing| thing.kind.is_none());
                let faction = self.out.faction(view, to);
                if let (true, Some(faction), false, false) =
                    (self.is_creature(who), faction, own(who), own(to))
                {
                    self.out.set_faction(who, faction);
                }
                Value::Int(0)
            }
            // `CSWSFaction::GetLeader`: of a creature's faction among the
            // table's others, the member of the highest challenge rating
            // (above 0, the first of equals); of the player's (row 0), the
            // member a player controls.
            GetFactionLeader => {
                let Some(faction) = self.character(object(args, 0)).map(|c| c.faction) else {
                    return maybe(None);
                };
                let members = view
                    .things
                    .iter()
                    .filter(|thing| thing.character.is_some_and(|c| c.faction == faction));
                let npcs = faction > 0 && usize::from(faction) < view.module.repute.rows.len();
                let leader = if npcs {
                    members
                        .filter_map(|thing| Some((self.instance(thing.id)?.challenge, thing.id)))
                        .fold((0.0, None), |(best, leader), (rating, id)| {
                            if rating > best {
                                (rating, Some(id))
                            } else {
                                (best, leader)
                            }
                        })
                        .1
                } else {
                    let controlled = self.first_seat_character();
                    let members: Vec<_> = members
                        .map(|thing| {
                            (
                                thing.id,
                                thing.character.is_some_and(|c| c.driver.is_some()),
                            )
                        })
                        .collect();
                    members
                        .iter()
                        .find(|(id, _)| Some(*id) == controlled)
                        .or_else(|| members.iter().find(|(_, driven)| *driven))
                        .map(|(id, _)| *id)
                };
                maybe(leader)
            }
            // A creature's armour class as its sheet stands (effects and
            // items in: `Sheet::defence`); an item, placeable or door has 0;
            // anything else -1.
            GetAC => {
                let who = object(args, 0);
                Value::Int(match (self.character(who), view.thing(who)) {
                    (Some(c), _) => c.sheet.defence(),
                    (None, Some(thing))
                        if matches!(thing.kind, Some(ObjectKind::Door | ObjectKind::Placeable)) =>
                    {
                        0
                    }
                    (None, None) if self.state.items.contains_key(&who.0) => 0,
                    _ => -1,
                })
            }
            // A creature's whole save (not its base, whatever nwscript.nss
            // says): its sheet's, effects in. [A door's and a placeable's own
            // Fort, Ref and Will are not kept: 0, as for anything else.]
            GetFortitudeSavingThrow | GetReflexSavingThrow | GetWillSavingThrow => {
                let index = match bound {
                    GetFortitudeSavingThrow => 0,
                    GetReflexSavingThrow => 1,
                    _ => 2,
                };
                Value::Int(
                    self.character(object(args, 0))
                        .map_or(0, |c| c.sheet.save(index)),
                )
            }
            // A creature's `ChallengeRating` as its template gives it; 0 for
            // anything else.
            GetChallengeRating => Value::Float(
                self.character(object(args, 0))
                    .and_then(|_| self.instance(object(args, 0)))
                    .map_or(0.0, |facts| facts.challenge),
            ),
            // The module's resref (`GetModuleName` is K1's title, and the
            // resref too in TSL).
            GetModuleFileName => string(view.module.name.as_str()),
            // KOTOR's Xbox Live packages: K1's PC and Mac releases ship the
            // first, Yavin Station (`liv_m99aa`, `planetary.2da` row 11),
            // which `k_pebn_galaxy` puts on the galaxy map by this check;
            // there are no others, and TSL ships none.
            GetIsLiveContentAvailable => {
                truth(int(args, 0) == LIVE_YAVIN && view.module.game != TSL)
            }
            // The PC build (TSL's scripts pick their mouse-and-keyboard
            // lines by it), and no pad to rumble.
            GetIsXBox | PlayRumblePattern | StopRumblePattern => Value::Int(0),
            // How often the original stepped an object or a mind far from
            // the player (TSL's budget): here every one is stepped every
            // tick, so these change nothing.
            SetCreatureAILevel | ResetCreatureAILevel => Value::Int(0),
            // TSL's (its AI's gunners finding a place to shoot from): sight
            // between the two places as given (scripts pass positions: the
            // feet), as its executable traces them, through the doors as
            // they stand; raised `SIGHT_CLEAR_M` only, so the floor they
            // stand on never counts (the executable's walkable faces do
            // not). [verify] that what blocks its sight (non-walkable
            // walkmesh faces, its rooms' line-of-sight surfaces) is what our
            // solid geometry is.
            HasLineOfSight => {
                let clear = self.book.scripts.sight.clear_m;
                let lift = |at: [f32; 3]| [at[0], at[1], at[2] + clear];
                truth((view.sees)(lift(vector(args, 0)), lift(vector(args, 1))))
            }
            // TSL's (`GetRandomDestination`): a place up to `range` metres
            // along each axis from the creature, as its executable picks
            // it (`random_destination`); (0, 0, 0) for one not a creature.
            GetRandomDestination => {
                let who = object(args, 0);
                match self.character(who).and(self.position(who)) {
                    Some(from) => Value::Vector(super::force::random_destination_with_rules(
                        from,
                        int(args, 1),
                        &mut |below| self.rng.below(below),
                        (view.floor, view.walks),
                        self.book,
                    )),
                    None => Value::Vector([0.0; 3]),
                }
            }
            // TSL's: an object drawn or not (`EnableRendering`).
            EnableRendering => {
                let who = object(args, 0);
                if who != ObjectId::INVALID {
                    self.out.changes.push(Change::Render {
                        who,
                        enabled: int(args, 1) != 0,
                    });
                }
                Value::Int(0)
            }
            // Whether the party may not leave the area for the Ebon Hawk
            // (`SetAreaUnescapable`: Korriban's tomb, the Star Forge).
            GetAreaUnescapable => truth(state.unescapable.contains(&key(&view.module.name))),
            SetAreaUnescapable => {
                let name = key(&view.module.name);
                if int(args, 0) != 0 {
                    state.unescapable.insert(name);
                } else {
                    state.unescapable.remove(&name);
                }
                Value::Int(0)
            }
            GetRacialType => Value::Int(
                self.character(object(args, 0))
                    .map(|c| i32::from(c.race))
                    .or_else(|| self.library.constant("RACIAL_TYPE_INVALID"))
                    .unwrap_or(-1),
            ),
            GetHitDice => Value::Int(
                self.character(object(args, 0))
                    .map_or(0, |c| i32::from(c.level)),
            ),
            // Known and paid for now, as K1's exe has it, not known alone:
            // the AI asks it before each power it queues (evil Bastila, 1 FP,
            // queued one she could not cast every round and never fought).
            GetHasSpell => {
                let row = u16::try_from(int(args, 0)).ok();
                truth(row.is_some_and(|row| self.can_cast(self.speaks_for(object(args, 1)), row)))
            }
            IsObjectPartyMember => truth(self.character(object(args, 0)).is_some_and(|c| c.party)),
            FindSubString => {
                let (text, part) = (text(args, 0), text(args, 1));
                let start = usize::try_from(int(args, 2)).unwrap_or(0);
                let chars: Vec<char> = text.chars().collect();
                let part: Vec<char> = part.chars().collect();
                let at = (start..=chars.len().saturating_sub(part.len()))
                    .find(|&at| chars.get(at..at + part.len()) == Some(&part[..]));
                Value::Int(at.map_or(-1, |at| at as i32))
            }
            TalentSpell => talent_value(u16::try_from(int(args, 0)).ok().map(Use::Power)),
            TalentFeat => talent_value(u16::try_from(int(args, 0)).ok().map(Use::Feat)),
            // Skills are not talents the sim uses.
            TalentSkill => talent_value(None),
            GetIsTalentValid => truth(talent(args, 0).is_some()),
            GetTypeFromTalent => {
                Value::Int(talent(args, 0).map_or(-1, |talent| talent_type(self.library, talent)))
            }
            GetIdFromTalent => Value::Int(match talent(args, 0) {
                Some(Use::Power(row) | Use::Feat(row)) => i32::from(row),
                None => -1,
            }),
            GetCategoryFromTalent => Value::Int(
                talent(args, 0).map_or(0, |talent| i32::from(self.facts(talent).category)),
            ),
            GetCreatureHasTalent => truth(
                talent(args, 0).is_some_and(|talent| self.has_talent(object(args, 1), talent)),
            ),
            GetCreatureTalentBest => {
                // The best: the highest challenge rating within the cap.
                let found =
                    self.talents_in(object(args, 2), int(args, 0), (int(args, 4), int(args, 5)));
                let cap = int(args, 1);
                let best = found
                    .iter()
                    .filter(|(_, maxcr)| i32::from(*maxcr) <= cap)
                    .fold(
                        None,
                        |best: Option<(Use, u8)>, &(talent, maxcr)| match best {
                            Some((_, most)) if most >= maxcr => best,
                            _ => Some((talent, maxcr)),
                        },
                    );
                talent_value(best.map(|(talent, _)| talent))
            }
            GetCreatureTalentRandom => {
                let found = self.talents_in(object(args, 1), int(args, 0), (-1, -1));
                let picked = (!found.is_empty())
                    .then(|| found[self.rng.below(found.len() as u32) as usize].0);
                talent_value(picked)
            }
            ActionUseTalentOnObject | ActionUseTalentAtLocation => {
                // At a location: the mind uses it at whom it fights.
                let target = if bound == ActionUseTalentOnObject {
                    object(args, 1)
                } else {
                    caller
                };
                // While a conversation holds the world a power used on an
                // object is cast as the executables cast every one
                // (`AddUseTalentOnObjectActions` hands a spell to
                // `AddCastSpellActions`): turned to its target, its clips
                // for their time, then its impact; the Star Forge's Malak
                // throws his saber and lightning on cue
                // (`k_psta_malaklght`). Out of one the mind fights with it.
                let held =
                    bound == ActionUseTalentOnObject && state.talk.holds_world(&view.seat_bodies());
                match talent(args, 0) {
                    Some(Use::Power(row))
                        if held
                            && !crate::combat::grenades::is_grenade(row)
                            && view.thing(target).is_some() =>
                    {
                        let cast = Action::Cast {
                            row,
                            target: Target::Object(target),
                            fake: false,
                            cheat: false,
                        };
                        self.queue(caller, cast)
                    }
                    // A talent of a creature's own AI is not queued when
                    // `leaves_talent_to_chooser` says so. While a
                    // conversation holds the world, every talent is kept,
                    // because the chooser chooses nothing then. The script
                    // still chose whom to fight (a feat's target, or an
                    // enemy a dropped power targeted), so the creature
                    // queues an attack on that target — or on whom it
                    // already fights when the talent targeted itself, a
                    // location, or a non-enemy — so dropping the talent
                    // after `ClearAllActions` does not leave the creature
                    // with no fight target and idle out of combat.
                    Some(talent)
                        if self.leaves_talent_to_chooser(
                            caller,
                            talent,
                            bound == ActionUseTalentOnObject && target == caller,
                        ) =>
                    {
                        self.log_own_talent(caller, talent, false);
                        let fought = || self.character(caller).and_then(|c| c.target);
                        let enemy = |on: &ObjectId| self.regard(caller, *on) == Some(Regard::Enemy);
                        let on = Some(target)
                            .filter(|on| *on != ObjectId::INVALID && *on != caller)
                            .filter(|on| matches!(talent, Use::Feat(_)) || enemy(on))
                            .or_else(fought);
                        match on {
                            Some(target) => {
                                let passive = false;
                                self.queue(caller, Action::Attack { target, passive })
                            }
                            None => Value::Int(0),
                        }
                    }
                    Some(talent) if target != ObjectId::INVALID => {
                        self.log_own_talent(caller, talent, true);
                        self.queue(caller, Action::Talent { talent, target })
                    }
                    _ => Value::Int(0),
                }
            }
            // `CSWSCreature::UseFeat`: an attack feat it has (`attack_feat`)
            // used on the target as `ActionUseTalentOnObject` uses one (its
            // best rank, as the mind picks it); a feat it lacks, or any other
            // (the guard stances have nothing here), does nothing.
            ActionUseFeat => match u16::try_from(int(args, 0)) {
                Ok(feat)
                    if attack_feat(feat, view.module.game == TSL)
                        && self.has_talent(caller, Use::Feat(feat))
                        && view.thing(object(args, 1)).is_some() =>
                {
                    self.log_own_talent(caller, Use::Feat(feat), true);
                    let action = Action::Talent {
                        talent: Use::Feat(feat),
                        target: object(args, 1),
                    };
                    self.queue(caller, action)
                }
                _ => Value::Int(0),
            },
            GetLastHostileTarget => maybe(self.character(object(args, 0)).and_then(|c| c.target)),
            GetIsDebilitated => truth(
                self.character(object(args, 0))
                    .is_some_and(|c| c.debilitated),
            ),
            GetLevelByClass => Value::Int(self.classes_now(object(args, 1)).map_or(0, |classes| {
                classes
                    .iter()
                    .filter(|(class, _)| i32::from(*class) == int(args, 0))
                    .map(|(_, levels)| i32::from(*levels))
                    .sum()
            })),
            GetClassByPosition => {
                // Positions count from 1; CLASS_TYPE_INVALID past its classes.
                // A class taken up with no level in it yet counts: both
                // games answer `AddMultiClass`'s class at once, before the
                // level-up that takes its first level.
                let at = usize::try_from(int(args, 0) - 1).ok();
                let class = at
                    .zip(self.classes_now(object(args, 1)))
                    .and_then(|(at, classes)| classes.get(at).copied())
                    .filter(|(class, _)| *class != u8::MAX);
                let invalid = || self.library.constant("CLASS_TYPE_INVALID").unwrap_or(-1);
                Value::Int(class.map_or_else(invalid, |(class, _)| i32::from(class)))
            }
            GetLastSpellCaster => maybe(
                state
                    .last
                    .get(&(caller.0, last::SPELL_CASTER))
                    .copied()
                    .map(ObjectId),
            ),
            GetLastSpell | GetLastSpellHarmful => {
                let kind = if bound == GetLastSpell {
                    last::SPELL
                } else {
                    last::SPELL_HARMFUL
                };
                Value::Int(state.last.get(&(caller.0, kind)).map_or(-1, |v| *v as i32))
            }
            // Its last attack action (`script::Step::attacking`): the AI's
            // round reads its last talent's code by it (`k_inc_generic`).
            GetLastAttackAction => {
                let name = match state.last.get(&(object(args, 0).0, last::ATTACK_ACTION)) {
                    Some(&last::ATTACK_POWER) => "ACTION_CASTSPELL",
                    Some(_) => "ACTION_ATTACKOBJECT",
                    None => "ACTION_INVALID",
                };
                self.action_value(name)
            }
            // Its last blow's result as `ATTACK_RESULT_*` names it (a
            // parried or deflected one as the game counts them; none yet:
            // ATTACK_RESULT_INVALID). The games have no dodge, so a blow
            // a `[sim]` mod says was dodged reads as a miss, as the games'
            // own scripts test for one.
            GetLastAttackResult => {
                use crate::combat::Outcome;
                let kept = state.last.get(&(object(args, 0).0, last::ATTACK_RESULT));
                let name = match kept.copied() {
                    Some(o) if o == Outcome::Hit as u32 => "ATTACK_RESULT_HIT_SUCCESSFUL",
                    Some(o) if o == Outcome::Critical as u32 => "ATTACK_RESULT_CRITICAL_HIT",
                    Some(o) if o == Outcome::Automatic as u32 => "ATTACK_RESULT_AUTOMATIC_HIT",
                    Some(o) if o == Outcome::Parried as u32 => "ATTACK_RESULT_PARRIED",
                    Some(o) if o == Outcome::Deflected as u32 => "ATTACK_RESULT_DEFLECTED",
                    Some(o) if o == Outcome::Refused as u32 => "ATTACK_RESULT_ATTACK_RESISTED",
                    Some(o) if o == Outcome::Miss as u32 || o == Outcome::Dodged as u32 => {
                        "ATTACK_RESULT_MISS"
                    }
                    _ => "ATTACK_RESULT_INVALID",
                };
                Value::Int(self.library.constant(name).unwrap_or(0))
            }
            // What `appearance.2da` has of a creature's body (`module::Body`):
            // its row (0 for none), its size (`CREATURE_SIZE_INVALID`), its
            // speed (`MOVEMENT_SPEED_IMMOBILE` for no creature, as the
            // game documents).
            GetAppearanceType | GetCreatureSize | GetCreatureMovmentType => {
                let who = object(args, 0);
                let body = self.instance(who).and_then(|facts| facts.body);
                // A character with no template here (a player's body): a
                // medium creature moving at the PC's speed, as KOTOR's
                // player is, of its persona's appearance; no creature at
                // all is immobile.
                let player = self
                    .persona(who)
                    .map(|persona| i32::from(persona.appearance));
                let character = self.character(who).is_some();
                let named =
                    |name: &str, fallback: i32| self.library.constant(name).unwrap_or(fallback);
                // A worn item's disguise stands for its appearance.
                let disguise = self.character(who).and_then(|c| c.sheet.gear.disguise);
                // One a script changed it to stands for its template's.
                let changed = self.character(who).and_then(|c| c.look.appearance);
                Value::Int(match (bound, body) {
                    (GetAppearanceType, _) if let Some(row) = disguise => i32::from(row),
                    (GetAppearanceType, _) if let Some(row) = changed => i32::from(row),
                    (GetAppearanceType, Some(body)) => i32::from(body.appearance),
                    (GetAppearanceType, None) => player.unwrap_or(0),
                    (GetCreatureSize, Some(body)) => i32::from(body.size),
                    (GetCreatureMovmentType, Some(body)) => i32::from(body.movement),
                    (GetCreatureSize, None) if character => named("CREATURE_SIZE_MEDIUM", 3),
                    (GetCreatureMovmentType, None) if character => named("MOVEMENT_SPEED_PC", 0),
                    (GetCreatureMovmentType, None) => named("MOVEMENT_SPEED_IMMOBILE", 1),
                    _ => 0,
                })
            }
            GetWasForcePowerSuccessful => {
                truth(state.last.get(&(object(args, 0).0, last::POWER_LANDED)) == Some(&1))
            }
            GetLastForcePowerUsed | GetLastCombatFeatUsed => {
                let kind = if bound == GetLastForcePowerUsed {
                    last::FORCE_POWER
                } else {
                    last::COMBAT_FEAT
                };
                let row = state.last.get(&(object(args, 0).0, kind));
                Value::Int(row.map_or(-1, |row| *row as i32))
            }
            GetTotalDamageDealt => Value::Int(
                state
                    .last
                    .get(&(caller.0, last::DAMAGE))
                    .map_or(0, |hp| *hp as i32),
            ),
            EffectDamage => self.effect_value(Effect::Damage {
                amount: effects::amount(int(args, 0)),
                kind: effects::amount(int(args, 1)),
            }),
            EffectHeal => self.effect_value(Effect::Heal(effects::amount(int(args, 0)))),
            // Its third argument, `nNoFadeAway`, keeps the body.
            EffectDeath => self.effect_value(match int(args, 2) {
                0 => Effect::Death,
                _ => Effect::DeathKept,
            }),
            EffectHealForcePoints => {
                self.effect_value(Effect::HealForcePoints(effects::amount(int(args, 0))))
            }
            EffectDamageForcePoints => {
                self.effect_value(Effect::DamageForcePoints(effects::amount(int(args, 0))))
            }
            EffectLinkEffects => {
                let parts: Vec<Effect> = [1, 0]
                    .into_iter()
                    .filter_map(|at| self.effect_arg(args, at))
                    .collect();
                self.effect_value(Effect::Linked(parts))
            }
            // An icon linked before the effect, as KOTOR's
            // `ExecuteCommandSetEffectIcon` links its `EFFECT_ICON`: it
            // lasts as the effect does (`Modifies::Icon`, the HUD's arrows).
            SetEffectIcon => match self.effect_arg(args, 0) {
                Some(effect) => {
                    let raw = int(args, 1);
                    let mapped = if self.library.is_lent_script(self.script) {
                        self.library.lent_icon(raw)
                    } else {
                        raw
                    };
                    let row = mapped.clamp(0, i32::from(i16::MAX)) as i16;
                    let icon = Effect::Modifier {
                        modifies: Modifies::Icon,
                        amount: row,
                        of: 0,
                    };
                    self.effect_value(Effect::Linked(vec![icon, effect]))
                }
                None => args.first().cloned().unwrap_or(Value::Int(0)),
            },
            ApplyEffectToObject => {
                if let Some(effect) = self.effect_arg(args, 1) {
                    let seconds = float(args, 3);
                    self.apply_effect(
                        int(args, 0),
                        effect,
                        (object(args, 2), None),
                        caller,
                        seconds,
                    );
                }
                Value::Int(0)
            }
            ApplyEffectAtLocation => {
                // At a place: carried by the caller's character, if it is
                // one (a visual's event there, `script::effects`); from a
                // trigger, door or placeable (a blast set off as someone
                // walks in), by the party's leader, as a minigame's thing
                // hands its visuals over.
                if let (Some(effect), Some((at, _))) =
                    (self.effect_arg(args, 1), self.place(args, 2))
                {
                    let carrier = if self.character(caller).is_some() {
                        caller
                    } else {
                        self.view.party.first().copied().unwrap_or(caller)
                    };
                    self.apply_effect(
                        int(args, 0),
                        effect,
                        (carrier, Some(at)),
                        caller,
                        float(args, 3),
                    );
                }
                Value::Int(0)
            }
            CutsceneAttack => {
                // The script's outcome (C16): the attacker faces its target
                // for the round, and a hit's damage lands as its effect (a
                // miss, parry or deflection none); a gunner fires either as
                // its shot (`effects::Strike`). The attacker plays the
                // animation the script names (an `animations.2da` row: a
                // swing, a gunner's `b7a1`, played as given whatever the
                // row, as K1's executable plays it) and its target the
                // table's answer to it (`combat::rounds::Table::answer`; a
                // gun's, its plain damage or dodge clip), none where the
                // table has none; one whose target is attacking it back
                // takes the round's second half. The executable lands the
                // blow at once [verify: read in TSL only]; half a round on
                // here, as the Endar Spire's approved duels play.
                let target = object(args, 0);
                let landed = [
                    "ATTACK_RESULT_HIT_SUCCESSFUL",
                    "ATTACK_RESULT_CRITICAL_HIT",
                    "ATTACK_RESULT_AUTOMATIC_HIT",
                ]
                .iter()
                .any(|name| self.library.constant(name) == Some(int(args, 2)));
                if target != ObjectId::INVALID {
                    let animation = u16::try_from(int(args, 1))
                        .ok()
                        .filter(|row| *row > 0 && *row < effects::blows::ROWS)
                        .unwrap_or(0);
                    let parried = ["ATTACK_RESULT_PARRIED", "ATTACK_RESULT_DEFLECTED"]
                        .iter()
                        .any(|name| self.library.constant(name) == Some(int(args, 2)));
                    let kind = match (landed, parried) {
                        (true, _) => crate::combat::rounds::Answer::Damage,
                        (false, true) => crate::combat::rounds::Answer::Parry,
                        (false, false) => crate::combat::rounds::Answer::Dodge,
                    };
                    let answer = self.cutscene_answer(view, (caller, target), animation, kind);
                    let now = view.now_ms;
                    let swung_back = self
                        .state
                        .strikes
                        .iter()
                        .filter(|strike| {
                            strike.animation != 0
                                && strike.by == target
                                && strike.target == caller
                                && strike.due_ms > now
                        })
                        .map(|strike| strike.due_ms)
                        .max();
                    let begins = swung_back.filter(|_| animation != 0).unwrap_or(now);
                    self.state.last.insert((caller.0, last::SCENE_ROUND), 1);
                    self.queue(
                        caller,
                        Action::Attack {
                            target,
                            passive: true,
                        },
                    );
                    self.state.strikes.push(effects::Strike {
                        target,
                        by: caller,
                        amount: effects::amount(int(args, 3)),
                        due_ms: begins + super::actions::ROUND_MS / 2,
                        assured: false,
                        landed,
                        animation,
                        answer,
                        hit_ms: crate::combat::rounds::HALF_ROUND_MS,
                        began: animation == 0,
                        shots: Default::default(),
                    });
                }
                Value::Int(0)
            }
            SetListening => {
                let id = object(args, 0).0;
                if int(args, 1) != 0 {
                    state.listening.insert(id);
                } else {
                    state.listening.remove(&id);
                }
                Value::Int(0)
            }
            GetIsListening => truth(state.listening.contains(&object(args, 0).0)),
            SetListenPattern => {
                let patterns = state.patterns.entry(object(args, 0).0).or_default();
                let pattern = text(args, 1).to_string();
                patterns.retain(|(own, _)| *own != pattern);
                patterns.push((pattern, int(args, 2)));
                Value::Int(0)
            }
            GetListenPatternNumber => Value::Int(listen_pattern(state, caller)),
            GetLastSpeaker => maybe(
                state
                    .last
                    .get(&(caller.0, last::SPEAKER))
                    .copied()
                    .map(ObjectId),
            ),
            SpeakString | ActionSpeakString => {
                self.speak(caller, text(args, 0), int(args, 1));
                Value::Int(0)
            }
            GetLastHostileActor => {
                // Never a dead or destroyed one.
                let actor = state
                    .last
                    .get(&(object(args, 0).0, last::HOSTILE))
                    .map(|id| ObjectId(*id))
                    .filter(|id| {
                        view.thing(*id)
                            .is_some_and(|thing| thing.hp.is_none_or(|(hp, _)| hp > 0))
                    });
                maybe(actor)
            }
            // TSL's: a creature's only, as its executable keeps it (which
            // keeps it out of saves, and reads an unset one as object 0
            // [verify what that is]; here kept, and unset is none).
            SetHealTarget => {
                let healer = object(args, 0);
                if view
                    .thing(healer)
                    .is_some_and(|thing| thing.character.is_some())
                {
                    state
                        .last
                        .insert((healer.0, last::HEAL_TARGET), object(args, 1).0);
                }
                Value::Int(0)
            }
            GetHealTarget => {
                let healer = object(args, 0);
                maybe(
                    view.thing(healer)
                        .and_then(|thing| thing.character)
                        .and_then(|_| state.last.get(&(healer.0, last::HEAL_TARGET)))
                        .map(|id| ObjectId(*id)),
                )
            }
            // `GetHasFeat` asks the feat's uses left today, `GetFeatAcquired`
            // whether it is known; no feat of either game's table has daily
            // uses (`usesperday` blank throughout), so both are whether it
            // is known.
            GetHasFeat | GetFeatAcquired => truth(
                u16::try_from(int(args, 0))
                    .ok()
                    .zip(self.character(self.speaks_for(object(args, 1))))
                    .is_some_and(|(feat, c)| c.feats.has(feat)),
            ),
            // TSL's: the feat without its prerequisites, and what learning
            // it gives (`passive::learn`: Toughness for every level).
            GrantFeat => {
                let who = object(args, 1);
                if let (Ok(feat), Some(c)) = (u16::try_from(int(args, 0)), self.character(who)) {
                    let mut sheet = self.out.sheet(who, c.worn);
                    if !sheet.feats.has(feat) && feat < Feats::ROWS {
                        sheet.feats.insert(feat);
                        let levels = sheet.level;
                        crate::combat::passive::learn(&mut sheet, feat, levels);
                        self.out.changes.push(Change::Sheet { who, sheet });
                        if self.mirrors_to_guests(who) {
                            self.out.changes.push(Change::MirrorFeat { feat });
                        }
                    }
                }
                Value::Int(0)
            }
            GetHasSkill => truth(
                usize::try_from(int(args, 0))
                    .ok()
                    .zip(self.character(self.skilled(object(args, 1))))
                    .is_some_and(|(skill, c)| crate::stealth::has_skill(&c.sheet, skill)),
            ),
            // Both games': the rank with its effects and worn items, feats
            // and the key ability's modifier, as their executables read it
            // (`stealth::rank`); 0 for a skill it has no row for, −1 for
            // what is not a character.
            GetSkillRank => Value::Int(match self.character(self.skilled(object(args, 1))) {
                Some(c) => {
                    usize::try_from(int(args, 0)).map_or(0, |skill| self.skill_rank(&c, skill))
                }
                None => -1,
            }),
            GetCurrentForcePoints => Value::Int(
                self.character(object(args, 0))
                    .map_or(0, |c| c.fp / HUNDREDTHS),
            ),
            // With TSL's bonus Force points (`Sheet::force_points`).
            GetMaxForcePoints => Value::Int(
                self.character(object(args, 0))
                    .map_or(0, |c| i32::from(c.sheet.force_points())),
            ),
            GetLevelByPosition => {
                let at = usize::try_from(int(args, 0) - 1).ok();
                Value::Int(
                    at.zip(self.classes_now(object(args, 1)))
                        .and_then(|(at, classes)| classes.get(at).copied())
                        .map_or(0, |(_, levels)| i32::from(levels)),
                )
            }
            // What the power under way costs its caster: its row's cost as
            // TSL adjusts it (`power_cost`), under Force Body the share its
            // Force points pay (`effects::power_cost`), worked out as the
            // impact asks (the executable records it as the cast lands).
            GetSpellForcePointCost => Value::Int(
                self.spell
                    .and_then(|cast| match self.character(cast.caster) {
                        Some(c) => self.power_cost(cast.caster, &c, cast.row).map(|cost| {
                            let lasting = &c.lasting;
                            crate::combat::effects::power_cost(
                                lasting,
                                cost * HUNDREDTHS,
                                view.now_ms,
                            )
                            .0 / HUNDREDTHS
                        }),
                        None => view
                            .module
                            .force_costs
                            .get(usize::from(cast.row))
                            .map(|cost| i32::from(*cost)),
                    })
                    .unwrap_or(0),
            ),
            // Leaves a main character as it is: both executables'
            // `ExecuteCommandChangeFaction` (`ChangeToStandardFaction`, and
            // `ChangeFaction`) pass over a creature whose stats are a PC's,
            // so Dxun's battle circle (`a_circle_fight`, `tr_circle`: the PC
            // to Friendly 1 after each match) does not turn every Friendly 2
            // creature on the Exile (Dantooine's salvagers at the Enclave).
            // A door or placeable keeps its own in the scripts' state at
            // once (the Star Forge's stasis tanks turn neutral once their
            // Jedi is freed or killed). A creature the same script has just
            // made changes too, as it stands up (TSL's Exchange: `a_vula`
            // makes the first room's Gamorreans and turns them hostile when
            // the Exile came in without an appointment).
            ChangeToStandardFaction => {
                let who = object(args, 0);
                let own = view.thing(who).is_some_and(|thing| thing.kind.is_none());
                let faction = u8::try_from(int(args, 1));
                let situated = self.instance(who).is_some_and(|facts| {
                    matches!(facts.kind, ObjectKind::Door | ObjectKind::Placeable)
                });
                match (self.is_creature(who), faction, own) {
                    (true, Ok(faction), false) => {
                        self.out.set_faction(who, faction);
                    }
                    (false, Ok(faction), _) if situated => {
                        self.state.factions.insert(who.0, faction);
                        self.out.set_faction(who, faction);
                    }
                    _ => {}
                }
                Value::Int(0)
            }
            // Every character of one standard faction moved to another
            // (Korriban's academy turning on a spy: its neutrals and friends
            // made hostile). The party is not the friends' row's: it stays.
            ChangeFactionByFaction => {
                if let (Ok(from), Ok(faction)) =
                    (u8::try_from(int(args, 0)), u8::try_from(int(args, 1)))
                {
                    for thing in view.things {
                        if thing.character.is_some_and(|c| !c.party)
                            && self.out.faction(view, thing.id) == Some(from)
                        {
                            self.out.set_faction(thing.id, faction);
                        }
                    }
                }
                Value::Int(0)
            }
            // The executables' `CSWSCreature::CancelCombat` clears all its
            // actions first: the Star Forge's Malak drops the saber throw
            // still flying for the lightning that follows (`k_psta_malaklght`).
            CancelCombat => {
                let who = object(args, 0);
                if self.character(who).is_some() {
                    self.clear_all(who);
                    self.state
                        .strikes
                        .retain(|strike| strike.by != who || strike.began);
                    self.out.changes.push(Change::CancelCombat { who });
                }
                Value::Int(0)
            }
            // With the override the script lights the blade (`bPowered`) and
            // holds it lit over the game's own rule until it lets go (out of
            // a fight the game puts a saber out); an override putting it out
            // puts it out, and the game may light it again (no held-unlit
            // state); with no override the game decides again, and out of a
            // fight that is unlit [verify]. The transition (`bShowTransition`)
            // is the blade growing or shrinking as it always does.
            SetLightsaberPowered => {
                let who = object(args, 0);
                if self.character(who).is_some() {
                    let on = int(args, 1) != 0 && int(args, 2) != 0;
                    self.out
                        .changes
                        .push(Change::SaberPower { who, on, held: on });
                }
                Value::Int(0)
            }
            SetMinOneHP => {
                let who = object(args, 0);
                if let Some(c) = self.character(who) {
                    let mut sheet = self.out.sheet(who, c.worn);
                    if int(args, 1) != 0 {
                        sheet.flags |= flags::MIN_ONE_HP;
                    } else {
                        sheet.flags &= !flags::MIN_ONE_HP;
                    }
                    self.out.changes.push(Change::Sheet { who, sheet });
                }
                Value::Int(0)
            }
            // Its most hit points, and whole at them (xoreos's reading;
            // K1's `k_def_buff` raises a foe's by 100 for a strong player).
            SetMaxHitPoints => {
                let who = object(args, 0);
                if let Some(c) = self.character(who) {
                    let mut sheet = self.out.sheet(who, c.worn);
                    sheet.max_hp = int(args, 1).clamp(1, i32::from(u16::MAX)) as u16;
                    let hp = sheet.max_hp;
                    self.out.changes.push(Change::Sheet { who, sheet });
                    self.out.changes.push(Change::HitPoints { who, hp });
                }
                Value::Int(0)
            }
            // Kept after death (a scene's body) or not: its own, the
            // caller's (`world::scripts`: the dead fade otherwise).
            SetIsDestroyable => {
                if int(args, 0) == 0 {
                    state.kept.insert(caller.0);
                } else {
                    state.kept.remove(&caller.0);
                }
                Value::Int(0)
            }
            GetIsPoisoned => truth(
                self.character(object(args, 0))
                    .is_some_and(|c| c.poisoned.is_some()),
            ),
            GetMinOneHP => {
                let who = object(args, 0);
                truth(
                    self.character(who).is_some_and(|c| {
                        self.out.sheet(who, c.worn).flags & flags::MIN_ONE_HP != 0
                    }),
                )
            }
            // 0 (dark) to 100 (light); -1 for what is not a creature.
            GetGoodEvilValue => {
                let who = object(args, 0);
                Value::Int(
                    self.character(who)
                        .map_or(-1, |c| i32::from(self.out.sheet(who, c.worn).good_evil)),
                )
            }
            GetAlignmentGoodEvil => {
                let who = object(args, 0);
                Value::Int(self.character(who).map_or(-1, |c| {
                    alignment::side(self.out.sheet(who, c.worn).good_evil)
                }))
            }
            // TSL's: its companions follow through influence.
            AdjustAlignment if self.library.influences() => {
                let quiet = args.len() > 3 && int(args, 3) != 0;
                self.adjust_alignment(object(args, 0), (int(args, 1), int(args, 2)), quiet);
                Value::Int(0)
            }
            // K1's moves only the one named.
            AdjustAlignment => {
                let who = object(args, 0);
                if let Some(c) = self.character(who) {
                    let mut sheet = self.out.sheet(who, c.worn);
                    let was = sheet.good_evil;
                    sheet.good_evil =
                        alignment::shifted(sheet.good_evil, int(args, 1), int(args, 2));
                    // A player's character's shift is told, light or dark.
                    if sheet.good_evil != was && self.is_pc(who) {
                        let light = sheet.good_evil > was;
                        self.out.statuses.push(StatusKind::Alignment { light });
                    }
                    let good_evil = sheet.good_evil;
                    self.out.changes.push(Change::Sheet { who, sheet });
                    if self.mirrors_to_guests(who) {
                        self.out.changes.push(Change::MirrorAlignment { good_evil });
                    }
                }
                Value::Int(0)
            }
            SetGoodEvilValue => {
                let who = object(args, 0);
                if let Some(c) = self.character(who) {
                    let mut sheet = self.out.sheet(who, c.worn);
                    sheet.good_evil = int(args, 1).clamp(0, 100) as u8;
                    let good_evil = sheet.good_evil;
                    self.out.changes.push(Change::Sheet { who, sheet });
                    if self.mirrors_to_guests(who) {
                        self.out.changes.push(Change::MirrorAlignment { good_evil });
                    }
                }
                Value::Int(0)
            }
            GetSubRace => Value::Int(
                self.character(object(args, 0))
                    .map_or(0, |c| i32::from(c.subrace)),
            ),
            GetGender => Value::Int(
                self.character(object(args, 0))
                    .map_or(0, |c| i32::from(c.gender)),
            ),
            // One an encounter made (`crate::spawner`), while its link
            // stands: a save keeps none (QUIRKS.md Q-0261).
            GetIsEncounterCreature => Value::Int(i32::from(
                state.encounter_creatures.contains_key(&object(args, 0).0),
            )),
            GetEncounterActive
            | GetEncounterSpawnsMax
            | GetEncounterSpawnsCurrent
            | GetEncounterDifficulty => {
                let id = object(args, 0);
                let Some((_, encounter)) = crate::spawner::of(view, id) else {
                    return Value::Int(0);
                };
                let spawn = crate::spawner::spawn_of(state, id, encounter);
                Value::Int(match bound {
                    GetEncounterActive => i32::from(spawn.active),
                    GetEncounterSpawnsMax => spawn.respawns,
                    GetEncounterSpawnsCurrent => spawn.current_spawns,
                    _ => spawn.difficulty,
                })
            }
            // Made active, it spawns at once if a qualifying creature
            // already stands in it.
            SetEncounterActive => {
                let on = int(args, 0) != 0;
                crate::spawner::set_active_with_rules(
                    view,
                    state,
                    &mut *self.rng,
                    object(args, 1),
                    on,
                    self.book,
                );
                Value::Int(0)
            }
            SetEncounterSpawnsMax | SetEncounterSpawnsCurrent | SetEncounterDifficulty => {
                let (value, id) = (int(args, 0), object(args, 1));
                let Some((_, encounter)) = crate::spawner::of(view, id) else {
                    return Value::Int(0);
                };
                let difficulties = &view.module.encounter_tables.difficulties;
                let spawn = crate::spawner::spawn_of(state, id, encounter);
                match bound {
                    SetEncounterSpawnsMax => spawn.respawns = value,
                    SetEncounterSpawnsCurrent => spawn.current_spawns = value,
                    // `encdifficulty.2da`'s value for the row; without the
                    // table 0, a row past it no change (`SetDifficulty`).
                    _ if difficulties.is_empty() => spawn.difficulty = 0,
                    _ => {
                        if let Some(&found) = usize::try_from(value)
                            .ok()
                            .and_then(|row| difficulties.get(row))
                        {
                            spawn.difficulty = found;
                        }
                    }
                }
                Value::Int(0)
            }
            // An item used through an action is used on its user, while the
            // use runs (`Character::item_use`).
            GetAttemptedSpellTarget => maybe(
                view.intents
                    .get(&caller.0)
                    .filter(|intent| intent.talent.is_some())
                    .map(|intent| intent.target)
                    .or_else(|| {
                        let using = (view.thing(caller)).is_some_and(|thing| {
                            thing.character.is_some_and(|c| c.item_use.is_some())
                        });
                        using.then_some(caller)
                    }),
            ),
            GetAttemptedMovementTarget => maybe(
                state
                    .actions
                    .get(&caller.0)
                    .and_then(|queue| queue.first())
                    .and_then(|queued| match queued.action {
                        Action::Move {
                            to: Target::Object(id),
                            ..
                        } => Some(id),
                        _ => None,
                    }),
            ),
            GetFirstObjectInArea | GetFirstInPersistentObject | GetFirstObjectInShape => {
                let (kind, objects) = match bound {
                    // The area's objects of the type in the order both games
                    // keep them, by X coordinate, but the dead for good
                    // [verify in the exe]: TSL's battle of Khoonda ends when
                    // a mercenary's death script, counting the area's
                    // hostile creatures, finds none (`k_battle_death`), its
                    // own dying body among them otherwise.
                    GetFirstObjectInArea => {
                        let filter = int(args, 1);
                        let all = super::shapes::along_x(view.things.iter().filter(|t| {
                            self.of_type(t, filter) && !(t.character.is_some() && t.dead_for_good())
                        }));
                        // This walk is the caller's place in the area from
                        // here on (`shape_from_area`).
                        self.iterators.remove(&(caller.0, walk::SHAPE));
                        (walk::AREA, all)
                    }
                    // An encounter's: the area's objects of the type over
                    // its outline (`GetInActivateArea`).
                    GetFirstInPersistentObject
                        if let Some((facts, _)) = crate::spawner::of(view, object(args, 0)) =>
                    {
                        let filter = int(args, 1);
                        let inside = view
                            .things
                            .iter()
                            .filter(|t| crate::spawner::inside(facts, t.position))
                            .filter(|t| self.of_type(t, filter))
                            .map(|t| t.id)
                            .collect();
                        (walk::PERSISTENT, inside)
                    }
                    GetFirstInPersistentObject => {
                        let filter = int(args, 1);
                        let inside = state
                            .occupants
                            .get(&object(args, 0).0)
                            .cloned()
                            .unwrap_or_else(Vec::new);
                        let objects = inside
                            .into_iter()
                            .filter_map(|id| view.thing(ObjectId(id)))
                            .filter(|t| self.of_type(t, filter))
                            .map(|t| t.id)
                            .collect();
                        (walk::PERSISTENT, objects)
                    }
                    // In a cast's impact, whom JA's delivery caught (C10).
                    // An item its user used on itself had no delivery: its
                    // shape is the world's, as below (Manaan's sonic
                    // emitter kills the firaxan sharks round its user). So
                    // is a power JA has no shape for (`force::scripted`):
                    // its script's own shape, radius and origin decide.
                    // Classic combat has no delivery at all, so its casts
                    // find their targets as the original games do.
                    _ if let Some(cast) = self.spell.filter(|cast| {
                        cast.delivery != CastDelivery::Script
                            && !own_item_use(view, cast)
                            && !crate::combat::force::scripted(Some(self.library), cast.row)
                    }) =>
                    {
                        (walk::SHAPE, cast.caught.clone())
                    }
                    _ if self
                        .spell
                        .is_some_and(|cast| cast.delivery == CastDelivery::Script) =>
                    {
                        let filter = int(args, 4);
                        let things =
                            (view.things.iter()).filter(|t| !t.away && self.of_type(t, filter));
                        (walk::SHAPE, self.shape(args, caller).of(things))
                    }
                    _ => {
                        let at = self.place(args, 2).map_or([0.0; 3], |(at, _)| at);
                        let given = vector(args, 5);
                        let origin = if given == [0.0; 3] {
                            self.position(caller).unwrap_or(at)
                        } else {
                            given
                        };
                        (
                            walk::SHAPE,
                            self.in_shape(int(args, 0), float(args, 1), at, origin, int(args, 4)),
                        )
                    }
                };
                self.first(caller, kind, objects)
            }
            GetNextObjectInArea => self.next(caller, walk::AREA),
            GetNextInPersistentObject => self.next(caller, walk::PERSISTENT),
            GetNextObjectInShape => {
                self.shape_from_area(args, caller);
                self.next(caller, walk::SHAPE)
            }
            GetNearestObject => {
                let (filter, target) = (int(args, 0), object(args, 1));
                let Some(from) = self.position(target) else {
                    return maybe(None);
                };
                let found = view
                    .things
                    .iter()
                    .filter(|t| t.id != target && self.of_type(t, filter))
                    .map(|t| (distance(from, t.position), t.id))
                    .collect();
                Value::Object(nth_nearest(found, int(args, 2)))
            }
            ActionRandomWalk => self.queue(
                caller,
                Action::RandomWalk {
                    from: None,
                    to: None,
                },
            ),
            // The retail build: scripts skip their debug paths.
            ShipBuild => Value::Int(1),
            EffectAbilityIncrease | EffectAbilityDecrease => {
                let sign = if bound == EffectAbilityIncrease {
                    1
                } else {
                    -1
                };
                self.modifier(
                    Modifies::Ability,
                    sign * int(args, 1),
                    int(args, 0).clamp(0, 5) as u8,
                )
            }
            // Force points over the pool while it lasts (`k_def_buff`'s for
            // a strong player's foes): gained when it lands, lost past the
            // pool when it ends (`world::powers`).
            EffectTemporaryForcePoints => {
                self.modifier(Modifies::ForcePoints, int(args, 0).max(0), 0)
            }
            // Hit points taken first while it lasts (a battle stim's).
            EffectTemporaryHitpoints => self.modifier(Modifies::Vitality, int(args, 0).max(0), 0),
            // An energy shield: its `forceshields.2da` row's numbers.
            EffectForceShield => {
                let row = usize::try_from(int(args, 0)).ok();
                match row.and_then(|row| Some((row, self.library.shield(row)?))) {
                    Some((row, shield)) => self.effect_value(Effect::Shield {
                        row: row as u16,
                        types: shield.types,
                        points: shield.points,
                        vulnerable: shield.vulnerable,
                        resist: shield.resist,
                    }),
                    None => self.effect_value(Effect::Other("EffectForceShield".into())),
                }
            }
            EffectResurrection => {
                let percent = int(args, 0).clamp(0, 100) as u8;
                self.effect_value(Effect::Resurrection(percent))
            }
            EffectACIncrease | EffectACDecrease => {
                let sign = if bound == EffectACIncrease { 1 } else { -1 };
                self.modifier(Modifies::Defence, sign * int(args, 0), 0)
            }
            EffectSavingThrowIncrease | EffectSavingThrowDecrease => {
                let sign = if bound == EffectSavingThrowIncrease {
                    1
                } else {
                    -1
                };
                let save = int(args, 0);
                let of = SAVES
                    .iter()
                    .find(|(name, _)| self.library.constant(name) == Some(save))
                    .map_or(ALL_SAVES, |(_, of)| *of);
                self.modifier(Modifies::Save, sign * int(args, 1), of)
            }
            EffectAttackIncrease | EffectAttackDecrease => {
                let sign = if bound == EffectAttackIncrease { 1 } else { -1 };
                self.modifier(Modifies::Attack, sign * int(args, 0), 0)
            }
            EffectDamageIncrease | EffectDamageDecrease => {
                let sign = if bound == EffectDamageIncrease { 1 } else { -1 };
                self.modifier(Modifies::Damage, sign * int(args, 0), 0)
            }
            EffectDamageResistance => {
                self.by_types(Modifies::Resistance, int(args, 1), int(args, 0))
            }
            EffectDamageImmunityIncrease | EffectDamageImmunityDecrease => {
                let sign = if bound == EffectDamageImmunityIncrease {
                    1
                } else {
                    -1
                };
                self.by_types(Modifies::DamageImmunity, sign * int(args, 1), int(args, 0))
            }
            EffectImmunity => {
                self.modifier(Modifies::Immunity, 1, int(args, 0).clamp(0, 255) as u8)
            }
            EffectMovementSpeedIncrease | EffectMovementSpeedDecrease => {
                let sign = if bound == EffectMovementSpeedIncrease {
                    1
                } else {
                    -1
                };
                self.modifier(Modifies::Speed, sign * int(args, 0), 0)
            }
            EffectModifyAttacks => self.modifier(Modifies::Attacks, int(args, 0), 0),
            // `OnApplyHasteInternal`'s speed and dodge Defense with haste's
            // own part; no attack more.
            EffectHaste => {
                let parts = vec![
                    Effect::Modifier {
                        modifies: Modifies::Haste,
                        amount: 0,
                        of: 0,
                    },
                    Effect::Modifier {
                        modifies: Modifies::Speed,
                        amount: self.book.force_effects.haste.speed as i16,
                        of: 0,
                    },
                    Effect::Modifier {
                        modifies: Modifies::Defence,
                        amount: i16::from(self.book.force_effects.haste.defence),
                        of: 0,
                    },
                ];
                self.effect_value(Effect::Linked(parts))
            }
            // A percent of 1 to 100, else no effect; `EffectMissChance`
            // builds a concealment too, as both executables do.
            EffectConcealment | EffectMissChance => match int(args, 0) {
                percent @ 1..=100 => self.modifier(Modifies::Concealment, percent, 0),
                _ => Value::empty(script_ncs::Type::Effect),
            },
            // A power's row (-1: every power), no row past `spells.2da`'s.
            EffectSpellImmunity => match int(args, 0) {
                row if (-1..=self.library.talents.spells.len() as i32).contains(&row) => {
                    self.modifier(Modifies::SpellImmunity, row, 0)
                }
                _ => Value::empty(script_ncs::Type::Effect),
            },
            EffectKnockdown => self.effect_value(Effect::Knockdown),
            // A normal, darkness or improved one; any other type no effect.
            EffectInvisibility => {
                let kind = int(args, 0);
                let known = INVISIBILITY_TYPES
                    .iter()
                    .any(|name| self.library.constant(name) == Some(kind));
                if known {
                    self.modifier(Modifies::Invisibility, kind, 0)
                } else {
                    Value::empty(script_ncs::Type::Effect)
                }
            }
            // No less than 0 points and limit; a power past energy's, or
            // below none, is none's (`DAMAGE_POWER_NORMAL`).
            EffectDamageReduction => {
                let power = int(args, 1);
                let energy = self.library.constant("DAMAGE_POWER_ENERGY");
                let power = if (0..=energy.unwrap_or(0)).contains(&power) {
                    power
                } else {
                    self.library.constant("DAMAGE_POWER_NORMAL").unwrap_or(0)
                };
                self.effect_value(Effect::Ints {
                    modifies: Modifies::DamageReduction,
                    amount: int(args, 0).clamp(0, i32::from(i16::MAX)) as i16,
                    of: power.clamp(0, 255) as u8,
                    third: int(args, 2).max(0) as u32,
                })
            }
            // Points past the most (or below 0) are 1; a bonus outside
            // `DAMAGE_BONUS_1` to `DAMAGE_BONUS_2d6` none; a type past the
            // executable's last damage flag (or below 0) universal.
            EffectDamageShield => {
                let shield = &self.book.force_effects.damage_shield;
                let shield_most = shield.most_points;
                let shield_bonus_most =
                    shield.flat_below as i32 - 1 + shield.bonus_dice.len() as i32 / 2;
                let shield_last_flag = shield.last_type;
                let amount = {
                    let v = int(args, 0);
                    if (0..=shield_most).contains(&v) { v } else { 1 }
                };
                let bonus = {
                    let v = int(args, 1);
                    if (1..=shield_bonus_most).contains(&v) {
                        v
                    } else {
                        0
                    }
                };
                let universal = self.library.constant("DAMAGE_TYPE_UNIVERSAL").unwrap_or(0);
                let kind = {
                    let v = int(args, 2);
                    if (0..=shield_last_flag).contains(&v) {
                        v
                    } else {
                        universal
                    }
                };
                self.effect_value(Effect::Ints {
                    modifies: Modifies::DamageShield,
                    amount: amount as i16,
                    of: bonus as u8,
                    third: kind as u32,
                })
            }
            // `OnApplyForceDrain` takes the Force points as
            // `EffectDamageForcePoints` does; none to drain, no effect.
            EffectForceDrain => match u16::try_from(int(args, 0)) {
                Ok(points) if points > 0 => self.effect_value(Effect::DamageForcePoints(points)),
                _ => Value::empty(script_ncs::Type::Effect),
            },

            EffectSkillIncrease | EffectSkillDecrease => {
                let sign = if bound == EffectSkillIncrease { 1 } else { -1 };
                self.modifier(
                    Modifies::Skill,
                    sign * int(args, 1),
                    int(args, 0).clamp(0, 255) as u8,
                )
            }
            EffectAssuredHit => self.modifier(Modifies::AssuredHit, 1, 0),
            EffectAssuredDeflection => self.modifier(Modifies::AssuredDeflection, int(args, 0), 0),
            EffectForceResistanceIncrease => {
                self.modifier(Modifies::ForceResistance, int(args, 0), 0)
            }
            // TSL's: percent on the Force point regeneration's rate while
            // it lasts (`world::powers`).
            EffectFPRegenModifier => self.modifier(Modifies::FpRegen, int(args, 0), 0),
            EffectStunned => self.effect_value(Effect::Hold(Hold::Stun)),
            EffectChoke => self.effect_value(Effect::Hold(Hold::Choke)),
            EffectDroidStun => self.effect_value(Effect::Hold(Hold::DroidStun)),
            EffectWhirlWind => self.effect_value(Effect::Hold(Hold::Whirlwind)),
            EffectParalyze => self.effect_value(Effect::Hold(Hold::Paralyze)),
            // Held fast where it stands (the adhesive grenade's): a
            // paralysis here.
            EffectEntangle => self.effect_value(Effect::Hold(Hold::Paralyze)),
            // A `poison.2da` row's course.
            EffectPoison => match usize::try_from(int(args, 0))
                .ok()
                .and_then(|row| self.library.poison(row))
            {
                Some(course) => self.effect_value(Effect::Poison(course)),
                None => self.effect_value(Effect::Other("EffectPoison".into())),
            },
            EffectHorrified => self.effect_value(Effect::Hold(Hold::Fear)),
            EffectSleep => self.effect_value(Effect::Hold(Hold::Sleep)),
            // A cutscene's hold: the plain one's state, which no immunity
            // keeps off and nothing caps (`combat::effects::state`).
            EffectCutSceneParalyze | EffectCutSceneStunned | EffectCutSceneHorrified => {
                let state = match bound {
                    EffectCutSceneParalyze => state::PARALYZED,
                    EffectCutSceneStunned => state::STUNNED,
                    _ => state::HORRIFIED,
                };
                self.effect_value(Effect::State {
                    state,
                    cutscene: true,
                })
            }
            // TSL's own states: Force Crush's, a droid's confusion, a mind
            // trick and a droid's scramble.
            EffectCrush | EffectDroidConfused | EffectMindTrick | EffectDroidScramble => {
                let state = match bound {
                    EffectCrush => state::CRUSH,
                    EffectDroidConfused => state::DROID_CONFUSED,
                    EffectMindTrick => state::MIND_TRICK,
                    _ => state::DROID_SCRAMBLE,
                };
                self.effect_value(Effect::State {
                    state,
                    cutscene: false,
                })
            }
            EffectBlind => self.modifier(Modifies::Blind, 0, 0),
            // NWN's see-invisible is KOTOR's true seeing here.
            EffectTrueSeeing | EffectSeeInvisible => self.modifier(Modifies::TrueSeeing, 0, 0),
            // NWN's confusion and fright are KOTOR's states 1 and 2, which
            // both executables keep (`effects::state`).
            EffectConfused | EffectFrightened => self.effect_value(Effect::State {
                state: if bound == EffectConfused {
                    state::CONFUSED
                } else {
                    state::FRIGHTENED
                },
                cutscene: false,
            }),
            EffectForceResistanceDecrease => {
                self.modifier(Modifies::ForceResistance, -int(args, 0), 0)
            }
            MagicalEffect | SupernaturalEffect | ExtraordinaryEffect => {
                let subtype = match bound {
                    SupernaturalEffect => Subtype::Supernatural,
                    ExtraordinaryEffect => Subtype::Extraordinary,
                    _ => Subtype::Magical,
                };
                match self.effect_arg(args, 0) {
                    Some(effect) => self.effect_value(effect.marked(subtype)),
                    None => Value::empty(script_ncs::Type::Effect),
                }
            }
            // An effect's restriction to an alignment or a race is not kept:
            // the effect itself, as it was given.
            VersusAlignmentEffect | VersusRacialTypeEffect => args
                .first()
                .cloned()
                .unwrap_or(Value::empty(script_ncs::Type::Effect)),
            // An effect that is not on anyone yet answers too, as both
            // executables read it off the effect itself.
            GetEffectSubType => Value::Int(match (self.slot(args, 0), self.effect_arg(args, 0)) {
                (Some((_, lasting)), _) => lasting.subtype as i32,
                (None, None | Some(Effect::Slot { .. })) => 0,
                (None, Some(effect)) => effect.subtype() as i32,
            }),
            // A lasting effect runs for its time or until removed.
            GetEffectDurationType => Value::Int(match self.slot(args, 0) {
                Some((_, l)) if l.until == u64::MAX => self
                    .library
                    .constant("DURATION_TYPE_PERMANENT")
                    .unwrap_or(2),
                Some(_) => self
                    .library
                    .constant("DURATION_TYPE_TEMPORARY")
                    .unwrap_or(1),
                None => self.library.constant("DURATION_TYPE_INSTANT").unwrap_or(0),
            }),
            // No effect here comes from a feat, and nothing places an area
            // of effect: a documented no-op each.
            GetHasFeatEffect => Value::Int(0),
            GetAreaOfEffectCreator => maybe(
                self.spell
                    .and_then(|cast| cast.area_effect)
                    .map(|aoe| aoe.creator),
            ),
            // A power cast here never comes from an item: an item's use runs
            // its spell as its user's (`script::items`).
            GetSpellCastItem => maybe(None),
            // The caster's power did not work (`GetWasForcePowerSuccessful`);
            // the feedback line it names is not shown.
            SetForcePowerUnsuccessful => {
                let who = object(args, 1);
                self.state.last.insert((who.0, last::POWER_LANDED), 0);
                Value::Int(0)
            }
            TouchAttackMelee | TouchAttackRanged => {
                Value::Int(self.touch_attack(caller, object(args, 0), bound == TouchAttackRanged))
            }
            EffectFury => self.modifier(Modifies::Fury, 0, 0),
            EffectForceSight => self.modifier(Modifies::ForceSight, 0, 0),
            EffectBodyFuel => self.modifier(Modifies::BodyFuel, 0, 0),
            EffectPsychicStatic => self.modifier(Modifies::PsychicStatic, 0, 0),
            EffectForceBody => {
                self.modifier(Modifies::ForceBody, 0, int(args, 0).clamp(0, 2) as u8)
            }
            EffectFactionModifier => self.modifier(Modifies::Faction, int(args, 0), 0),
            EffectVPRegenModifier => self.modifier(Modifies::VpRegen, int(args, 0), 0),
            // Its hit points, and its interval in ms (the seconds × 1000,
            // cut).
            EffectRegenerate => {
                let interval = (float(args, 1) * 1000.0) as i32;
                self.modifier(
                    Modifies::Regenerate,
                    interval,
                    int(args, 0).clamp(0, 255) as u8,
                )
            }
            // The appearance it draws its target as, while it lasts.
            EffectDisguise => {
                let row = int(args, 0).clamp(0, i32::from(i16::MAX)) as i16;
                self.effect_value(Effect::Modifier {
                    modifies: Modifies::Disguise,
                    amount: row,
                    of: 0,
                })
            }
            EffectVisualEffect => self.effect_value(Effect::Visual {
                row: u16::try_from(int(args, 0)).ok(),
                from: None,
                part: 0,
            }),
            EffectBeam => self.effect_value(Effect::Visual {
                row: u16::try_from(int(args, 0)).ok(),
                from: Some(object(args, 1)),
                part: int(args, 2).clamp(0, 255) as u8,
            }),
            GetFirstEffect => {
                let owner = object(args, 0);
                // Its lasting effects, then its poison (`POISON_ID`).
                let slots: Vec<ObjectId> = self
                    .character(owner)
                    .map(|c| {
                        let poison = c.poisoned.map(|_| ObjectId(POISON_ID));
                        c.lasting
                            .iter()
                            .flatten()
                            .map(|l| ObjectId(l.id))
                            .chain(poison)
                            .collect()
                    })
                    .unwrap_or_else(Vec::new);
                self.first(owner, walk::EFFECTS, slots);
                self.walked_effect(owner, 0)
            }
            GetNextEffect => {
                let owner = object(args, 0);
                let at = self
                    .iterators
                    .get(&(owner.0, walk::EFFECTS))
                    .map_or(0, |(_, at)| *at);
                self.next(owner, walk::EFFECTS);
                self.walked_effect(owner, at)
            }
            GetIsEffectValid => truth(match self.effect_arg(args, 0) {
                Some(Effect::Slot { .. }) => self.slot(args, 0).is_some(),
                Some(_) => true,
                None => false,
            }),
            GetEffectType => Value::Int(match self.slot(args, 0) {
                // A state's by its number (the executable's table).
                Some((_, l)) if l.modifies == Modifies::State => state::effect_type(l.of),
                Some((_, l)) if l.modifies == Modifies::Hold && state::effect_type(l.of) != 0 => {
                    state::effect_type(l.of)
                }
                Some((_, l)) => self
                    .library
                    .constant(effect_type(l.modifies, l.amount))
                    .unwrap_or(0),
                None => 0,
            }),
            GetEffectCreator => maybe(self.slot(args, 0).map(|(_, l)| ObjectId(l.by))),
            GetEffectSpellId => Value::Int(self.slot(args, 0).map_or(-1, |(_, l)| {
                if l.spell == u16::MAX {
                    -1
                } else {
                    i32::from(l.spell)
                }
            })),
            RemoveEffect => {
                if let Some((owner, lasting)) = self.slot(args, 1) {
                    let after = self.state.applied.len() as u32;
                    self.state.removed.push((owner.0, Some(lasting.id), after));
                }
                Value::Int(0)
            }
            // TSL's: the lasting visuals of that `visualeffects.2da` row on
            // it (`k_fab_fade_sp` takes its fade-in's shimmer, 8000, off
            // again). [verify] what other effects' IDs are.
            RemoveEffectByID => {
                let (owner, row) = (object(args, 0), int(args, 1));
                let ids: Vec<u32> = self.character(owner).map_or(Vec::new(), |c| {
                    c.lasting
                        .iter()
                        .flatten()
                        .filter(|l| l.modifies == Modifies::Visual && i32::from(l.amount) == row)
                        .map(|l| l.id)
                        .collect()
                });
                let after = self.state.applied.len() as u32;
                for id in ids {
                    self.state.removed.push((owner.0, Some(id), after));
                }
                Value::Int(0)
            }
            ClearAllEffects => {
                let after = self.state.applied.len() as u32;
                self.state.removed.push((caller.0, None, after));
                Value::Int(0)
            }
            // TSL's: the first lasting effect on it of the given effect's
            // kind and first two numbers (`exact_match`), nothing else
            // compared; the given one never applied.
            RemoveEffectByExactMatch => {
                let owner = object(args, 0);
                let found = self.effect_arg(args, 1).and_then(|effect| {
                    let c = self.character(owner)?;
                    c.lasting
                        .into_iter()
                        .flatten()
                        .find(|l| exact_match(&effect, l))
                });
                if let Some(lasting) = found {
                    let after = self.state.applied.len() as u32;
                    self.state.removed.push((owner.0, Some(lasting.id), after));
                }
                Value::Int(0)
            }
            // Its immunity effects and worn items' alone (an immunity to all
            // counting), for a type within 1 to 33; no feats, no mind
            // umbrella. `oVersus` limits nothing: no immunity here is kept
            // for a race or side only.
            GetIsImmune => {
                let kind = int(args, 1);
                let immune = (1..34).contains(&kind)
                    && self
                        .character(object(args, 0))
                        .is_some_and(|c| immune_effect(&c, kind as u8, now));
                truth(immune)
            }
            // At once, when both are in the area: turned along the line from
            // the other to it (in 3D; one standing on the other turns not).
            FaceObjectAwayFromObject => {
                let facer = object(args, 0);
                if let (Some(from), Some(other)) =
                    (self.position(facer), self.position(object(args, 1)))
                {
                    let away: [f32; 3] = std::array::from_fn(|i| from[i] - other[i]);
                    if away.iter().map(|v| v * v).sum::<f32>() > 1e-4 {
                        let yaw = crate::math::atan2_deg(away[1], away[0]);
                        self.out.changes.push(Change::Face { who: facer, yaw });
                    }
                }
                Value::Int(0)
            }
            GetHasSpellEffect => {
                let spell = int(args, 0);
                truth(self.character(object(args, 1)).is_some_and(|c| {
                    c.lasting
                        .iter()
                        .flatten()
                        .any(|l| i32::from(l.spell) == spell)
                }))
            }
            EventSpellCastAt => Value::Event(self.state.spell_event((
                object(args, 0),
                int(args, 1),
                int(args, 2) != 0,
            ))),
            GetSpellId => Value::Int(self.spell.map_or(-1, |cast| i32::from(cast.row))),
            GetSpellTargetObject => maybe(self.spell.map(|cast| cast.target)),
            // Whom its power under way is for (its script's talent), else
            // whom its last power reached (companions turn on the leader's).
            GetSpellTarget => {
                let who = object(args, 0);
                let using = view
                    .intents
                    .get(&who.0)
                    .filter(|intent| matches!(intent.talent, Some(Use::Power(_))));
                let reached = state.last.get(&(who.0, last::SPELL_TARGET));
                maybe(
                    using
                        .map(|intent| intent.target)
                        .or(reached.map(|id| ObjectId(*id))),
                )
            }
            GetSpellTargetLocation => {
                let at = self.spell.map_or([0.0; 3], |cast| cast.at);
                Value::Location(self.state.location(at, 0.0))
            }
            GetSpellSaveDC => {
                let row = self.spell.map(|cast| cast.row);
                if let Some(aoe) = self.spell.and_then(|cast| cast.area_effect) {
                    let dc = self.character(aoe.creator).map_or(aoe.stored_dc, |c| {
                        crate::combat::force::save_dc_for_with_rules(
                            &c.sheet,
                            aoe.last_power.or(row),
                            self.book,
                        )
                    });
                    Value::Int(dc)
                } else {
                    Value::Int(
                        self.character(caller).map_or(
                            self.book.scripts.answers.no_caster_dc,
                            |c| {
                                crate::combat::force::save_dc_for_with_rules(
                                    &c.sheet, row, self.book,
                                )
                            },
                        ),
                    )
                }
            }
            GetCasterLevel => Value::Int(
                self.character(object(args, 0))
                    .map_or(0, |c| i32::from(c.sheet.level)),
            ),
            ResistForce => {
                // 1 when the target resists (`combat::force::resistance`).
                let source_id = object(args, 0);
                let target_id = object(args, 1);
                let Some(target) = self.character(target_id) else {
                    return Value::Int(0);
                };
                // Immune to the power being cast (`DoSpellImmunity`): 2.
                let casting = self.spell.map_or(-1, |cast| i32::from(cast.row));
                if target.lasting.iter().flatten().any(|l| {
                    l.until > now
                        && l.modifies == Modifies::SpellImmunity
                        && (l.amount == -1 || i32::from(l.amount) == casting)
                }) {
                    return Value::Int(2);
                }
                // Non-hostile powers cannot be resisted (K1/TSL `ResistForce`).
                if let Some(cast) = self.spell
                    && self
                        .library
                        .spell_facts(cast.row)
                        .is_some_and(|facts| !facts.hostile)
                {
                    return Value::Int(0);
                }
                // A throw's delivery already rolled this and the target did
                // not resist (`Cast::rolled`).
                if self.spell.is_some_and(|cast| {
                    cast.caster == source_id && cast.rolled_for(target_id).is_some()
                }) {
                    return Value::Int(0);
                }
                let caster_level = if let Some(aoe) = self.spell.and_then(|cast| cast.area_effect) {
                    i32::from(aoe.level)
                } else if let Some(cast) = self.spell.filter(|cast| cast.from_item) {
                    let innate = i32::from(self.library.spell(cast.row).innate);
                    (2 * innate - 1).max(0)
                } else {
                    let Some(source) = self.character(source_id) else {
                        return Value::Int(0);
                    };
                    i32::from(source.sheet.level)
                };
                // Force resistance effects keep the single highest value (up to
                // `force.rolls.resistance_most`), minus any resistance penalty.
                let cap = self.book.force.rolls.resistance_most;
                let granted = target
                    .lasting
                    .iter()
                    .flatten()
                    .filter(|l| {
                        l.until > now && l.modifies == Modifies::ForceResistance && l.amount > 0
                    })
                    .map(|l| i32::from(l.amount))
                    .max()
                    .unwrap_or(0)
                    .min(cap);
                let penalty = target
                    .lasting
                    .iter()
                    .flatten()
                    .filter(|l| {
                        l.until > now && l.modifies == Modifies::ForceResistance && l.amount < 0
                    })
                    .map(|l| -i32::from(l.amount))
                    .max()
                    .unwrap_or(0);
                let base = crate::combat::force::resistance_with_rules(
                    target.sheet.level,
                    target.absorbing,
                    granted,
                    self.book,
                );
                let resistance = (base - penalty).max(0);
                if resistance <= 0 {
                    return Value::Int(0);
                }
                let d20 = self.rng.below(20) as i32 + 1;
                truth(d20 + caster_level < resistance)
            }
            FortitudeSave | ReflexSave | WillSave => {
                // 0 failed, 1 saved, 2 immune.
                let index = match bound {
                    FortitudeSave => 0,
                    ReflexSave => 1,
                    _ => 2,
                };
                let Some(them) = self.character(object(args, 0)) else {
                    return Value::Int(0);
                };
                if save_immunity(self.library, int(args, 2))
                    .is_some_and(|kind| immune(&them, kind, now))
                {
                    return Value::Int(2);
                }
                // A throw's delivery already rolled the Reflex save
                // (`Cast::rolled`): its answer stands.
                let rolled = self
                    .spell
                    .filter(|_| index == 1)
                    .and_then(|cast| cast.rolled_for(object(args, 0)));
                let saved = rolled.unwrap_or_else(|| {
                    let d20 = self.rng.below(20) as i32 + 1;
                    d20 + them.sheet.save(index) >= int(args, 1)
                });
                if !saved {
                    let save = crate::combat::force::HoldSave {
                        index: index as u8,
                        dc: int(args, 1),
                    };
                    self.failed.push((object(args, 0), object(args, 3), save));
                }
                // A failed save against Force Scream covers the ears for
                // the rulebook's time (`Hold::Ears`). TSL's impact script
                // asks no droid, and a droid never covers them.
                let scream = self
                    .spell
                    .filter(|cast| crate::combat::force::crowd::scream(cast.row))
                    .map(|cast| cast.caster);
                if let Some(caster) = scream
                    && !saved
                    && them.sheet.flags & flags::DROID == 0
                {
                    let until = now + crate::combat::force::ja::EARS_MS;
                    let target = (object(args, 0), None);
                    let ears = vec![Effect::Hold(Hold::Ears)];
                    self.carry((ears, Subtype::Magical), target, caster, Some(until));
                }
                truth(saved)
            }
            // A Reflex save against the DC divides the damage
            // (`REFLEX_DIVISOR`, rounded down); one that is not a
            // character takes it whole.
            GetReflexAdjustedDamage => {
                let damage = int(args, 0);
                let Some(them) = self.character(object(args, 1)) else {
                    return Value::Int(damage);
                };
                // A throw's delivery already rolled it (`Cast::rolled`).
                let rolled = self.spell.and_then(|cast| cast.rolled_for(object(args, 1)));
                let saved = rolled.unwrap_or_else(|| {
                    let d20 = self.rng.below(20) as i32 + 1;
                    d20 + them.sheet.save(1) >= int(args, 2)
                });
                Value::Int(if saved {
                    damage / self.book.scripts.answers.reflex_divisor
                } else {
                    damage
                })
            }
            // A creature's score (`ABILITY_*` 0 to 5); 0 for anything else.
            GetAbilityScore => Value::Int(
                usize::try_from(int(args, 1))
                    .ok()
                    .filter(|ability| *ability < 6)
                    .zip(self.character(self.speaks_for(object(args, 0))))
                    .map_or(0, |(ability, c)| i32::from(c.sheet.abilities[ability])),
            ),
            GetAbilityModifier => {
                let ability = int(args, 0).clamp(0, 5) as usize;
                Value::Int(
                    self.character(self.speaks_for(object(args, 1)))
                        .map_or(0, |c| {
                            c.sheet
                                .modifier(crate::combat::sheet::Ability::ALL[ability])
                        }),
                )
            }
            GetIsLinkImmune => {
                let immune_to = self.character(object(args, 0)).is_some_and(|c| {
                    self.effect_arg(args, 1).is_some_and(|effect| {
                        effect.leaves().iter().any(|leaf| match leaf {
                            Effect::Hold(hold) => {
                                hold.immunity().is_some_and(|kind| immune(&c, kind, now))
                            }
                            // A state's link's immunities (a cutscene's too:
                            // only applying it skips them).
                            Effect::State { state, .. } => state::link_immunities(*state)
                                .iter()
                                .any(|kind| immune_effect(&c, *kind, now)),
                            _ => false,
                        })
                    })
                });
                truth(immune_to)
            }
            // A push outside a cast (a scene's blast, a story's shove) is
            // the script's alone: it throws its target down, away from its
            // centre or its maker. In a cast's impact (a power, a grenade's
            // burst) the shove is the delivery's, JA's (I22 C10), except where
            // the script pushes (`Cast::script_pushes`): in Classic combat, and
            // in a mod's power that does not push by itself.
            EffectForcePushed | EffectForcePushTargeted
                if (self.spell).is_none_or(|cast| cast.script_pushes(self.library.shapes())) =>
            {
                let from = (bound == EffectForcePushTargeted)
                    .then(|| self.place(args, 0).map(|(at, _)| at))
                    .flatten();
                self.effect_value(Effect::Pushed { from })
            }
            EffectForceJump => self.effect_value(Effect::ForceJump {
                target: object(args, 0),
                advanced: int(args, 1),
            }),
            // A deliberate deviation (I22 C10: JA delivers, KOTOR decides): in
            // real-time combat the shove (except in `Cast::script_pushes`) and
            // the thrown blade are JA's own delivery, so these change nothing
            // here. The fizzle's and the resist's own looks (K1's exe:
            // `v_fizzle_imp` on the hand's `fxfail` hook, `v_fresist_imp` on
            // `fxresist`, with the resist's animation) are not drawn yet
            // [verify].
            EffectForceFizzle
            | EffectForceResisted
            | EffectForcePushed
            | EffectForcePushTargeted
            | EffectLightsaberThrow => self.effect_value(Effect::Visual {
                row: None,
                from: None,
                part: 0,
            }),
            // A room's own clip (the turret's skybox, `scriptloop0<n>`),
            // played by the view; each room keeps the last one played on it.
            PlayRoomAnimation => {
                let room = crate::snapshot::room_key(text(args, 0));
                let anim = int(args, 1).clamp(0, 255) as u8;
                let since_ms = self.view.now_ms;
                self.area_sound(|area| {
                    area.play_room(crate::snapshot::RoomAnim {
                        room,
                        anim,
                        since_ms,
                    })
                });
                Value::Int(0)
            }
            SoundObjectPlay
            | SoundObjectStop
            | SoundObjectFadeAndStop
            | SoundObjectSetVolume
            | SoundObjectSetFixedVariance => {
                use crate::snapshot::sound;
                let (state, volume, pitch) = match bound {
                    SoundObjectPlay => (Some(sound::PLAYING), None, None),
                    SoundObjectSetVolume => {
                        (None, Some(1 + int(args, 1).clamp(0, 127) as u8), None)
                    }
                    // A speed the sound plays at from then on (the swoop's
                    // engine rising with its gear).
                    SoundObjectSetFixedVariance => {
                        let hundredths = (float(args, 1) * 100.0).round().clamp(0.0, 65534.0);
                        (None, None, Some(1 + hundredths as u16))
                    }
                    _ => (Some(sound::STOPPED), None, None),
                };
                // A stop's fade: the swoop's last engine loop eases out as
                // the next begins.
                let fade = match bound {
                    SoundObjectFadeAndStop => {
                        Some((float(args, 1) * 1000.0).round().clamp(0.0, 65535.0) as u16)
                    }
                    SoundObjectStop => Some(0),
                    _ => None,
                };
                let object = object(args, 0);
                // A co-op race's run keeps its own (each seat hears its
                // run's, M10).
                let kept = super::minigame::voice(
                    self,
                    caller,
                    crate::minigame::Voice {
                        object: object.0,
                        state,
                        volume,
                        pitch,
                        plays: 0,
                        fade,
                    },
                    bound == SoundObjectPlay,
                );
                if kept {
                    return Value::Int(0);
                }
                self.out.changes.push(Change::Sound {
                    object,
                    state,
                    volume,
                    pitch,
                    play: bound == SoundObjectPlay,
                    fade,
                });
                Value::Int(0)
            }
            // Heard at the caller by every player (`Notice::Sound`), when
            // its turn in the caller's queue comes, as TSL's executable
            // queues it (`Action::Sound`). The module, the area and a dead
            // character have no queue that runs, so theirs plays at once
            // [verify a dead one's in the exes].
            PlaySound => {
                let resref = text(args, 0);
                let queues = view.thing(caller).is_some_and(|thing| !thing.dead());
                if queues {
                    let resref = resref.to_string();
                    self.queue(caller, Action::Sound { resref })
                } else {
                    let sound = crate::notice::Sound::new(caller.0, resref);
                    self.tell(None, Notice::Sound(sound))
                }
            }
            SoundObjectGetVolume => Value::Int(
                view.thing(object(args, 0))
                    .and_then(|thing| thing.sound)
                    .filter(|(_, volume)| *volume > 0)
                    .map_or(127, |(_, volume)| i32::from(volume) - 1),
            ),
            MusicBackgroundPlay | MusicBackgroundStop | MusicBattlePlay | MusicBattleStop
            | AmbientSoundPlay | AmbientSoundStop => {
                use crate::snapshot::sound;
                let state = match bound {
                    MusicBackgroundPlay | MusicBattlePlay | AmbientSoundPlay => sound::PLAYING,
                    _ => sound::STOPPED,
                };
                self.area_sound(|area| {
                    let track = match bound {
                        MusicBackgroundPlay | MusicBackgroundStop => &mut area.music,
                        MusicBattlePlay | MusicBattleStop => &mut area.battle,
                        _ => &mut area.ambient,
                    };
                    track.state = state;
                });
                Value::Int(0)
            }
            MusicBackgroundChangeDay
            | MusicBackgroundChangeNight
            | MusicBattleChange
            | AmbientSoundChangeDay
            | AmbientSoundChangeNight => {
                let row = u16::try_from(int(args, 1)).ok();
                self.area_sound(|area| match bound {
                    MusicBackgroundChangeDay => area.music.day = row,
                    MusicBackgroundChangeNight => area.music.night = row,
                    MusicBattleChange => area.battle.day = row,
                    AmbientSoundChangeDay => area.ambient.day = row,
                    _ => area.ambient.night = row,
                });
                Value::Int(0)
            }
            AmbientSoundSetDayVolume | AmbientSoundSetNightVolume => {
                let volume = 1 + int(args, 1).clamp(0, 127) as u8;
                self.area_sound(|area| area.ambient.volume = volume);
                Value::Int(0)
            }
            // The track scripts set, else none known here (−1: the ARE's).
            MusicBackgroundGetDayTrack
            | MusicBackgroundGetNightTrack
            | MusicBackgroundGetBattleTrack => {
                let area = self.out.area_sound.as_ref().unwrap_or(&view.area_sound);
                let row = match bound {
                    MusicBackgroundGetDayTrack => area.music.day,
                    MusicBackgroundGetNightTrack => area.music.night,
                    _ => area.battle.day,
                };
                Value::Int(row.map_or(-1, i32::from))
            }
            CreateItemOnObject
            | CreateItemOnFloor
            | GetItemInSlot
            | GetFirstItemInInventory
            | GetNextItemInInventory
            | GetItemPossessedBy
            | GetItemPossessor
            | GetBaseItemType
            | GetWeaponRanged
            | GetItemHasItemProperty
            | GetItemStackSize
            | GetNumStackedItems
            | SetItemStackSize
            | GetItemCharges
            | SetItemCharges
            | DestroyObject
            | ActionEquipItem
            | ActionUnequipItem
            | ActionGiveItem
            | GiveItem
            | ActionTakeItem
            | GetGold
            | GiveGoldToCreature
            | TakeGoldFromCreature
            | GetPlotFlag
            | SetPlotFlag
            | GetIdentified
            | SetIdentified
            | SetItemNonEquippable
            | GetGoldPieceValue => self.item_call(bound, caller, args),
            AddAvailableNPCByObject
            | AddAvailableNPCByTemplate
            | RemoveAvailableNPC
            | IsAvailableCreature
            | AddPartyMember
            | RemovePartyMember
            | IsNPCPartyMember
            | GetPartyMemberCount
            | SetPartyLeader
            | GetNPCAIStyle
            | SetNPCAIStyle
            | GetPartyAIStyle
            | SetPartyAIStyle
            | GetSoloMode
            | SetSoloMode
            | GetPlayerRestrictMode
            | SetPlayerRestrictMode
            | GetNPCSelectability
            | SetNPCSelectability
            | RemoveNPCFromPartyToBase
            | RebuildPartyTable
            | SaveNPCByObject => self.party_call(bound, args),
            // TSL's duel rules (`party::forfeit`).
            SetForfeitConditions => {
                self.state.party.forfeit = int(args, 0) as u32;
                Value::Int(0)
            }
            GetLastForfeitViolation => Value::Int(self.state.party.violation as i32),
            GetInfluence | SetInfluence | ModifyInfluence => self.influence_call(bound, args),
            AddAvailablePUPByTemplate
            | AddAvailablePUPByObject
            | AssignPUP
            | SpawnAvailablePUP
            | AddPartyPuppet
            | GetPUPOwner
            | GetIsPuppet
            | SavePUPByObject
            | ActionFollowOwner => self.puppet_call(bound, caller, args),
            // TSL's: a creature that does not turn to face whom it talks
            // with (`Step::turn`), or does again.
            SetOrientOnClick => {
                let who = object(args, 0);
                self.state.orient_on_click.insert(who.0, int(args, 1) != 0);
                Value::Int(0)
            }
            // TSL's: the object updated wherever it stands, and so found by a
            // conversation's line beyond the speakers' reach (the
            // executable's `ExecuteCommandForceAlwaysUpdate` sets the flag
            // `GetNearestObjectByName` lets past its radius): Kavar and
            // Talia in 512OND's throne room, 1400 m from Dhagon's office.
            SetForceAlwaysUpdate => {
                let who = object(args, 0);
                if who != ObjectId::INVALID {
                    if int(args, 1) != 0 {
                        self.state.always_update.insert(who.0);
                    } else {
                        self.state.always_update.remove(&who.0);
                    }
                }
                Value::Int(0)
            }
            // TSL's: whether the creature holds the meditative stance, which
            // only its stance action puts it in (the executable's
            // `AIActionStanceMeditative`): no action here takes that stance
            // yet, so none does.
            IsMeditating => Value::Int(0),
            // TSL's: the party's natural healing off, until turned on again
            // (`world::powers`' regeneration).
            DisableHealthRegen => {
                self.state.party.no_regen = int(args, 0) != 0;
                Value::Int(0)
            }
            AddJournalQuestEntry | RemoveJournalQuestEntry | GetJournalEntry => {
                self.journal_call(bound, args)
            }
            GiveXPToCreature | SetXP | GetXP | GivePlotXP | GetJournalQuestExperience => {
                self.xp_call(bound, args)
            }
            AddMultiClass => {
                let class = u8::try_from(int(args, 0)).ok();
                self.multiclass(object(args, 1), class);
                Value::Int(0)
            }
            GetLockKeyRequired
            | GetLockLockable
            | GetLockUnlockDC
            | GetLockLockDC
            | ActionUnlockObject
            | ActionLockObject
            | GetIsDoorActionPossible
            | DoDoorAction => self.lock_call(bound, caller, args),
            GetIsTrapped
            | GetTrapBaseType
            | GetTrapDetectable
            | GetTrapDisarmable
            | GetTrapFlagged
            | GetTrapOneShot
            | GetTrapDetectDC
            | GetTrapDisarmDC
            | GetTrapKeyTag
            | GetTrapCreator
            | GetTrapDetectedBy
            | SetTrapDetectedBy
            | SetTrapDisabled
            | GetLastTrapDetected
            | GetLastDisarmed
            | GetNearestTrapToObject
            | VersusTrapEffect
            | AwardStealthXP
            | GetStealthXPEnabled
            | SetStealthXPEnabled
            | GetCurrentStealthXP
            | SetCurrentStealthXP
            | GetMaxStealthXP
            | SetMaxStealthXP
            | GetStealthXPDecrement
            | SetStealthXPDecrement
            | IsStealthed
            | GetOwnerDemolitionsSkill
            | SpawnMine
            | DetonateMine => self.trap_call(bound, caller, args),
            GetSpellBaseForcePointCost
            | GetSpellFormMask
            | GetSpellAcquired
            | GrantSpell
            | IsFormActive
            | SetCurrentForm
            | IsInTotalDefense
            | AddBonusForcePoints
            | SetBonusForcePoints
            | GetBonusForcePoints
            | AdjustCreatureAttributes
            | AdjustCreatureSkills
            | ModifyFortitudeSavingThrowBase
            | ModifyReflexSavingThrowBase
            | ModifyWillSavingThrowBase
            | GetSkillRankBase
            | GetRacialSubType
            | IsRunning
            | GetCombatActionsPending
            | SetFakeCombatState
            | CreatureFlourishWeapon
            | ForceHeartbeat => self.force_call(bound, args),
            // The party table keeps one creature for each companion: one
            // spawned again while its creature is here is that creature,
            // moved to the place, as the executable's `AddMember` moves a
            // puppet that is here [verify the executable's own handling].
            // TSL's Bao-Dur joins by being spawned, added, removed and
            // spawned again (`a_baodur_join`): a second one had stayed at
            // the wreck, the one `GetObjectByTag("BaoDur")` then found. And
            // Nar Shaddaa's Atton, spawned to warn the player, is spawned
            // again by the first line of the warning he speaks
            // (`a_atton_cut_1`): another in his place had ended it.
            SpawnAvailableNPC => {
                let npc = u8::try_from(int(args, 0)).ok();
                let had = npc
                    .and_then(|npc| self.state.party.available.get(&npc))
                    .and_then(|slot| slot.object)
                    .map(ObjectId)
                    .filter(|old| self.exists(*old) && !self.destroyed(*old));
                let spawned = match (had, self.place(args, 1)) {
                    (Some(old), Some((at, yaw))) => {
                        match self.out.made.iter_mut().find(|made| made.id == old) {
                            Some(made) => (made.at, made.yaw) = (at, yaw),
                            None => self.out.changes.push(Change::Jump {
                                who: old,
                                to: at,
                                yaw,
                                queued: false,
                            }),
                        }
                        Some(old)
                    }
                    (None, Some((at, yaw))) => npc.and_then(|npc| {
                        super::make_npc(self.library, self.view, self.state, self.out, npc, at, yaw)
                    }),
                    (_, None) => None,
                };
                // TSL's executable puts the companion it spawns in the
                // player's faction, whether or not it joins the party. Its
                // template's own faction would make it an enemy of Friendly
                // 2: Onderon's Tobin, revived by a Kreia `a_end_game` made,
                // fought her through `506kreia` [verify in K1's exe].
                if let Some(who) = spawned {
                    let faction = crate::combat::sheet::factions::PLAYER;
                    self.out.set_faction(who, faction);
                }
                Value::Object(spawned.unwrap_or(ObjectId::INVALID))
            }
            // The party table keeps the companion as it stands now.
            SaveNPCState => {
                if let Ok(npc) = u8::try_from(int(args, 0)) {
                    super::keep_npc(self.view, self.state, self.out, npc);
                }
                Value::Int(0)
            }
            SwitchPlayerCharacter => self.switch_player(int(args, 0)),
            // Creatures, placeables and waypoints; other kinds are not
            // made in play yet.
            CreateObject => {
                // A creature, a placeable, a waypoint or a store, of the
                // templates the module's plan gathered (`Library::creature`,
                // `placeable`, `waypoint`, `store`).
                let kind = [
                    ObjectKind::Creature,
                    ObjectKind::Placeable,
                    ObjectKind::Waypoint,
                    ObjectKind::Store,
                ]
                .into_iter()
                .find(|kind| self.library.object_types.get(kind).copied() == Some(int(args, 0)));
                let template = resref(text(args, 1));
                let placed = match kind {
                    Some(ObjectKind::Waypoint) => self.library.waypoint(&template),
                    Some(ObjectKind::Store) => self.library.store(&template),
                    _ => None,
                };
                let known = match kind {
                    Some(ObjectKind::Creature) => self.library.creature(&template).is_some(),
                    Some(ObjectKind::Waypoint | ObjectKind::Store) => placed.is_some(),
                    Some(_) => self.library.placeable(&template).is_some(),
                    None => false,
                };
                let made = known
                    .then(|| self.place(args, 2))
                    .flatten()
                    .and_then(|(at, yaw)| match placed {
                        Some(facts) => {
                            super::make_placed(self.library, self.state, self.out, facts, at, yaw)
                        }
                        None => self.make(&template, at, yaw),
                    });
                if made.is_none() {
                    self.trace(&format!(
                        "  not made: type {} template {:?}",
                        int(args, 0),
                        text(args, 1)
                    ));
                }
                Value::Object(made.unwrap_or(ObjectId::INVALID))
            }
            GetRunScriptVar => Value::Int(self.event.script_var),
            GetUserDefinedEventNumber => Value::Int(self.event.number),
            GetLoadFromSaveGame => Value::Int(i32::from(state.load_from_save)),
            DelayCommand => {
                if let Some(code) = action(args, 1) {
                    let ms = u64::from(seconds_ms(float(args, 0)));
                    let talk = super::dialogue::running(&state.talk, &self.event);
                    let run = deferring_run(&self.event, caller);
                    let ai = self.event.ai == Some(caller);
                    state.defer(
                        now + ms,
                        caller,
                        self.script,
                        code,
                        (
                            self.spell.map(super::Cast::deferred),
                            talk,
                            self.event.cue,
                            run,
                            ai,
                        ),
                        self.library.script_digest(self.script),
                    );
                    if let Some(deferred) = state.delayed.last_mut() {
                        deferred.bench = self.benched;
                    }
                }
                Value::Int(0)
            }
            AssignCommand => {
                let target = object(args, 0);
                if let Some(code) = action(args, 1).filter(|_| target != ObjectId::INVALID) {
                    let talk = super::dialogue::running(&state.talk, &self.event);
                    let run = deferring_run(&self.event, caller);
                    let ai = self.event.ai == Some(target);
                    let carried = (
                        self.spell.map(super::Cast::deferred),
                        talk,
                        self.event.cue,
                        run,
                        ai,
                    );
                    let digest = self.library.script_digest(self.script);
                    self.out.assigned.push(state.next);
                    state.defer(now, target, self.script, code, carried, digest);
                }
                Value::Int(0)
            }
            ExecuteScript => {
                self.execute(&resref(text(args, 0)), object(args, 1), int(args, 2));
                Value::Int(0)
            }
            SignalEvent if handle(args, 1).0 & SPELL_EVENT != 0 => {
                // A spell cast at the target: its hook, the caster, the
                // spell and whether harmful kept for `GetLastSpell…`.
                let target = object(args, 0);
                if let Some((caster, spell, harmful)) = self.state.spell_event_at(handle(args, 1))
                    && let Some(script) = view.hook(target, Hook::SpellCastAt)
                {
                    let last = &mut self.state.last;
                    last.insert((target.0, last::SPELL_CASTER), caster.0);
                    last.insert((target.0, last::SPELL), spell as u32);
                    last.insert((target.0, last::SPELL_HARMFUL), u32::from(harmful));
                    self.state.pending.push_back(Pending::new(&script, target));
                }
                Value::Int(0)
            }
            SignalEvent => {
                let target = object(args, 0);
                if let Some(script) = view.hook(target, Hook::UserDefined) {
                    let mut pending = Pending::new(&script, target);
                    pending.number = handle(args, 1).0 as i32;
                    pending.ai = self.event.ai == Some(target);
                    pending.origin_cell = state.current_cell;
                    pending.after = state.next;
                    state.pending.push_back(pending);
                }
                Value::Int(0)
            }
            // The event carries its number (only user-defined events are
            // made so far).
            EventUserDefined => Value::Event(Handle(int(args, 0) as u32)),
            ActionDoCommand => match action(args, 0) {
                Some(deferred) => self.queue(
                    caller,
                    Action::Code {
                        script: self.script.to_string(),
                        deferred,
                        ai: self.event.ai == Some(caller),
                        code: self.library.script_digest(self.script),
                        origin_cell: self.state.current_cell,
                    },
                ),
                None => Value::Int(0),
            },
            ActionWait => self.queue(
                caller,
                Action::Wait {
                    ms: seconds_ms(float(args, 0)),
                },
            ),
            ActionMoveToObject | ActionForceMoveToObject => {
                let force_ms =
                    (bound == ActionForceMoveToObject).then(|| seconds_ms(float(args, 3)));
                self.queue(
                    caller,
                    Action::Move {
                        to: Target::Object(object(args, 0)),
                        run: int(args, 1) != 0,
                        range: float(args, 2),
                        force_ms,
                    },
                )
            }
            ActionMoveToLocation | ActionForceMoveToLocation => match self.place(args, 0) {
                Some((at, yaw)) => {
                    let force_ms =
                        (bound == ActionForceMoveToLocation).then(|| seconds_ms(float(args, 2)));
                    self.queue(
                        caller,
                        Action::Move {
                            to: Target::Point(at, yaw),
                            run: int(args, 1) != 0,
                            range: self.book.scripts.moves.move_to_location_range,
                            force_ms,
                        },
                    )
                }
                None => Value::Int(0),
            },
            // A move to a place `fMoveAwayRange` from what it flees, picked
            // as it is asked for (`away`); nothing when it is that far
            // already, or what it flees is not here.
            ActionMoveAwayFromObject => {
                let (from, threat) = (self.position(caller), self.position(object(args, 0)));
                let to = from
                    .zip(threat)
                    .and_then(|(from, threat)| self.away(from, threat, float(args, 2)));
                match to {
                    Some((at, yaw)) => self.queue(
                        caller,
                        Action::Move {
                            to: Target::Point(at, yaw),
                            run: int(args, 1) != 0,
                            range: 0.0,
                            force_ms: None,
                        },
                    ),
                    None => Value::Int(0),
                }
            }
            // A companion runs back to within its following distance of the
            // party's leader (its mind follows on from there); the leader
            // and those outside the party stay.
            ActionFollowLeader => {
                let party = self.party();
                // A companion a seat drives is its player's to move (I30
                // P2): the AI's following is for those nobody plays.
                let driven = self
                    .character(caller)
                    .is_some_and(|character| character.driver.is_some());
                match party.first() {
                    Some(&leader) if leader != caller && party.contains(&caller) && !driven => self
                        .queue(
                            caller,
                            Action::Move {
                                to: Target::Object(leader),
                                run: true,
                                range: self.book.minds.tasks.follow_near * collision::UNIT,
                                force_ms: None,
                            },
                        ),
                    _ => Value::Int(0),
                }
            }
            // The executable's follow pair, queued at the end: kept up with
            // the object at the distance asked (no less than a puppet's
            // least), until a clear.
            ActionForceFollowObject => match object(args, 0) {
                ObjectId::INVALID => Value::Int(0),
                followed => self.queue(
                    caller,
                    Action::Follow {
                        object: followed,
                        range: float(args, 1).fmax(self.book.scripts.moves.follow_least),
                    },
                ),
            },
            ActionPickUpItem | ActionPutDownItem => {
                let (item, played) = (object(args, 0), false);
                let action = if bound == ActionPickUpItem {
                    Action::PickUp { item, played }
                } else {
                    Action::PutDown { item, played }
                };
                self.queue(caller, action)
            }
            ActionEquipMostDamagingMelee | ActionEquipMostDamagingRanged => {
                use crate::inventory::slots;
                let ranged = bound == ActionEquipMostDamagingRanged;
                let off_hand = !ranged && int(args, 1) != 0;
                let slot = if off_hand {
                    slots::LEFT_WEAPON
                } else {
                    slots::RIGHT_WEAPON
                };
                // One of a stack, as `ActionEquipItem` (Juhani's two
                // lightsabers on Dantooine are one stack).
                let best = (!super::grappled(view, caller))
                    .then(|| self.most_damaging(caller, ranged, slot))
                    .flatten();
                if let Some(best) = best.and_then(|best| self.state.one_of(best)) {
                    let back = items::holder(view, &self.state.party, caller);
                    let catalog = self.library.items();
                    self.state
                        .equip(catalog, self.out, best, caller.0, slot, back);
                    super::forfeit_equip(self.library, view, self.state, caller, (best.0, slot));
                }
                Value::Int(0)
            }
            // `CSWSCreature::EquipMostEffectiveArmor`: of the armour it
            // carries and may wear, the one of the most armour class (its
            // base's and its properties'), worn if better than what it wears.
            ActionEquipMostEffectiveArmor => {
                use crate::inventory::slots;
                let best = self.most_effective_armour(caller);
                if let Some(best) = best.and_then(|best| self.state.one_of(best)) {
                    let back = items::holder(view, &self.state.party, caller);
                    let catalog = self.library.items();
                    self.state
                        .equip(catalog, self.out, best, caller.0, slots::BODY, back);
                    super::forfeit_equip(
                        self.library,
                        view,
                        self.state,
                        caller,
                        (best.0, slots::BODY),
                    );
                }
                Value::Int(0)
            }
            // TSL's: the weapon sets exchanged when it comes to the front
            // (`actions`: the queue cleared, an attack on again in combat).
            ActionSwitchWeapons => self.queue(caller, Action::SwitchWeapons),
            ActionJumpToObject => self.queue(
                caller,
                Action::Jump {
                    to: Target::Object(object(args, 0)),
                },
            ),
            ActionJumpToLocation => match self.place(args, 0) {
                Some((at, yaw)) => self.queue(
                    caller,
                    Action::Jump {
                        to: Target::Point(at, yaw),
                    },
                ),
                None => Value::Int(0),
            },
            JumpToObject | JumpToLocation => {
                let place = if bound == JumpToObject {
                    view.thing(object(args, 0))
                        .map(|thing| (thing.position, thing.yaw))
                } else {
                    self.place(args, 0)
                };
                if let Some((to, yaw)) = place {
                    self.state.end_forced_move(caller);
                    self.out.changes.push(Change::Jump {
                        who: caller,
                        to,
                        yaw,
                        queued: true,
                    });
                }
                Value::Int(0)
            }
            ActionOpenDoor | ActionCloseDoor => self.queue(
                caller,
                Action::Door {
                    door: object(args, 0),
                    open: bound == ActionOpenDoor,
                },
            ),
            // Shuts the door at once, queued behind nothing and with no
            // walk to it, as K1's Yavin station's abort script has it shut
            // behind the party (nwscript.nss: "a hack").
            YavinHackCloseDoor => {
                self.out.changes.push(Change::Door {
                    door: object(args, 0),
                    open: false,
                    by: caller,
                });
                Value::Int(0)
            }
            ActionUseObject | ActionInteractObject => self.queue(
                caller,
                Action::UseObject {
                    object: object(args, 0),
                },
            ),
            // KOTOR's script semantics, everywhere, not only while the world
            // is held: queued, `animation_ms` long, except one that
            // loops on, which plays at once as a queued one would be taken
            // (`takes`). `PlayAnimation` plays at once, a negative duration
            // looping until stopped; its lengths are the queued ones'
            // [verify]. With any other duration it clears its caller's
            // queue first, as both executables do.
            ActionPlayAnimation | PlayAnimation => {
                let tsl = crate::combat::passive::Game::named(&view.module.game)
                    == crate::combat::passive::Game::Tsl;
                let animation = self.library.script_animation(int(args, 0), tsl);
                let (speed, seconds) = (float(args, 1), float(args, 2));
                // A placeable's transition (a Star Map unfolding) lasts its
                // clip's length. The actions queued after it wait for it.
                let transition = (view
                    .facts(caller)
                    .filter(|f| f.kind == ObjectKind::Placeable))
                .and_then(|facts| facts.transitions.iter().find(|(a, _)| *a == animation))
                .map(|(_, ms)| *ms);
                let clip = (self.view.appearance(caller))
                    .and_then(|row| self.library.clip_ms(row, animation))
                    .or(transition);
                let ms = match bound == PlayAnimation && seconds < 0.0 {
                    true => u32::MAX,
                    false => animation_ms(animation, (speed, seconds), clip, tsl, self.book),
                };
                let action = Action::Animate { animation, ms };
                if bound == PlayAnimation && seconds >= 0.0 {
                    self.clear_all(caller);
                }
                let at_once = bound == PlayAnimation || loops_on(animation, seconds, tsl);
                if !at_once {
                    if !self.queued_long(caller, (animation, ms)) {
                        self.queue(caller, action);
                    }
                } else if bound == PlayAnimation || self.takes(caller, &action) {
                    self.out.changes.push(Change::Animate {
                        who: caller,
                        play: (animation, ms),
                        origin: crate::combat::idle::ActingOrigin::Script,
                    });
                }
                Value::Int(0)
            }
            ActionStartConversation
            | BeginConversation
            | SpeakOneLinerConversation
            | BarkString
            | GetIsInConversation
            | GetIsConversationActive
            | GetPCSpeaker
            | ActionPauseConversation
            | ActionResumeConversation
            | SetCustomToken
            | SetDialogPlaceableCamera
            | SetLockOrientationInDialog
            | SetLockHeadFollowInDialog
            | GetScriptParameter
            | GetScriptStringParameter => self.talk(bound, caller, args),
            // The caller gives up (`surrender`).
            SurrenderToEnemies | SurrenderRetainBuffs => {
                let keeps = bound == SurrenderRetainBuffs;
                surrender(view, self.state, self.out, caller, keeps, self.book);
                Value::Int(0)
            }
            // Queued: the surrender comes when it is reached.
            ActionSurrenderToEnemies => self.queue(caller, Action::Surrender),
            // A cast at an object or a place (`Action::Cast`), its row within
            // `spells.2da` and its projectile's path type within 0 to 4: a
            // fake one only looks cast (and needs its caller commandable no
            // more than it needs the power); a real one, `bCheat` aside, is a
            // power its caller knows.
            ActionCastSpellAtObject
            | ActionCastSpellAtLocation
            | ActionCastFakeSpellAtObject
            | ActionCastFakeSpellAtLocation => {
                let at_object =
                    matches!(bound, ActionCastSpellAtObject | ActionCastFakeSpellAtObject);
                let fake = matches!(
                    bound,
                    ActionCastFakeSpellAtObject | ActionCastFakeSpellAtLocation
                );
                let path = int(
                    args,
                    if fake {
                        2
                    } else if at_object {
                        5
                    } else {
                        4
                    },
                );
                let row = u16::try_from(int(args, 0))
                    .ok()
                    .filter(|row| usize::from(*row) < self.library.talents.spells.len());
                let target = if at_object {
                    let id = object(args, 1);
                    view.thing(id).map(|_| Target::Object(id))
                } else {
                    self.place(args, 1).map(|(at, yaw)| Target::Point(at, yaw))
                };
                let cheat = !fake && int(args, 3) != 0;
                match (row, target) {
                    (Some(row), Some(target)) if (0..=4).contains(&path) => {
                        let cast = Action::Cast {
                            row,
                            target,
                            fake,
                            cheat,
                        };
                        if fake {
                            self.state.queue(caller, cast);
                        } else {
                            self.queue(caller, cast);
                        }
                        Value::Int(0)
                    }
                    _ => Value::Int(0),
                }
            }
            // At once, as TSL's executable uses a skill: stealth turns its
            // mode off, or on where the player's stealth key would (ranks,
            // a stealth unit worn, out of combat); the other skills' uses
            // are not kept (a gap, by skill).
            ActionUseSkill => {
                let skill = int(args, 0);
                let stealth = self.library.constant("SKILL_STEALTH") == Some(skill);
                match self.character(caller) {
                    Some(c) if stealth => {
                        let game = crate::combat::passive::Game::named(&self.view.module.game);
                        let on = !c.stealth
                            && crate::combat::passive::can_enter_stealth(&c.worn, game)
                            && !c.in_combat;
                        self.out.changes.push(Change::Stealth { who: caller, on });
                    }
                    _ => {
                        let gap = format!("ActionUseSkill (skill {skill})");
                        *self.report.gaps.entry(gap).or_insert(0) += 1;
                    }
                }
                Value::Int(0)
            }
            // What the events kept (`last`): the attack's weapon, the
            // blocking door (its walker's `OnBlocked`, `world::scripts`), the
            // blocking creature and the hostile met going round one (none
            // here: the walker steps round bodies itself, and
            // `k_def_pathfail01` never runs), the item a disturbance moved.
            GetLastWeaponUsed | GetBlockingCreature | GetFoundEnemyCreature => {
                let kind = match bound {
                    GetLastWeaponUsed => last::WEAPON,
                    GetBlockingCreature => last::BLOCKING_CREATURE,
                    _ => last::FOUND_ENEMY,
                };
                maybe(
                    state
                        .last
                        .get(&(object(args, 0).0, kind))
                        .map(|id| ObjectId(*id)),
                )
            }
            GetBlockingDoor | GetInventoryDisturbItem => {
                let kind = if bound == GetBlockingDoor {
                    last::BLOCKING_DOOR
                } else {
                    last::DISTURB_ITEM
                };
                maybe(state.last.get(&(caller.0, kind)).map(|id| ObjectId(*id)))
            }
            // Every creature here of one faction joins another and stops
            // (the Star Forge's turned Jedi).
            SurrenderByFaction => {
                if let (Ok(from), Ok(faction)) =
                    (u8::try_from(int(args, 0)), u8::try_from(int(args, 1)))
                {
                    for thing in view.things {
                        if thing.character.as_ref().is_some_and(|c| !c.party)
                            && self.out.faction(view, thing.id) == Some(from)
                        {
                            self.out.set_faction(thing.id, faction);
                            self.stop(thing.id);
                        }
                    }
                }
                Value::Int(0)
            }
            ClearAllActions => {
                self.clear_all(caller);
                Value::Int(0)
            }
            GetCurrentAction => {
                let who = object(args, 0);
                // An item used through an action is its current action
                // while the use runs (`Character::item_use`).
                let using = (view.thing(who)).and_then(|thing| thing.character?.item_use);
                let front = state.actions.get(&who.0).and_then(|queue| queue.first());
                let name = match (using, front) {
                    (Some(row), _) => Action::Talent {
                        talent: Use::Power(row),
                        target: who,
                    }
                    .constant(),
                    (None, Some(queued)) => queued.action.constant(),
                    (None, None) => "ACTION_INVALID",
                };
                self.action_value(name)
            }
            SetCommandable => {
                let target = object(args, 1);
                if int(args, 0) != 0 {
                    state.uncommandable.remove(&target.0);
                } else {
                    state.uncommandable.insert(target.0);
                }
                Value::Int(0)
            }
            GetCommandable => truth(!state.uncommandable.contains(&object(args, 0).0)),
            SetFacing => {
                self.out.changes.push(Change::Face {
                    who: caller,
                    yaw: float(args, 0),
                });
                Value::Int(0)
            }
            SetFacingPoint => {
                if let Some(from) = self.position(caller) {
                    let to = vector(args, 0);
                    let yaw = crate::math::atan2_deg(to[1] - from[1], to[0] - from[0]);
                    self.out.changes.push(Change::Face { who: caller, yaw });
                }
                Value::Int(0)
            }
            Random => {
                let bound = int(args, 0);
                Value::Int(if bound > 0 {
                    self.rng.below(bound as u32) as i32
                } else {
                    0
                })
            }
            Dice(sides) => {
                let n = int(args, 0).max(1);
                Value::Int((0..n).map(|_| self.rng.below(sides) as i32 + 1).sum())
            }
            IntToString => string(int(args, 0).to_string()),
            FloatToString => {
                let (width, decimals) = (
                    int(args, 1).max(0) as usize,
                    int(args, 2).clamp(0, 9) as usize,
                );
                // With no decimals the game keeps the point ("4."): the
                // swoop's heartbeat builds "camshake4" and "cDistL4" from
                // it and cuts its last character off [verify in the game].
                let point = if decimals == 0 { "." } else { "" };
                let number = format!("{:.decimals$}{point}", float(args, 0));
                string(format!("{number:>width$}"))
            }
            IntToFloat => Value::Float(int(args, 0) as f32),
            FloatToInt => Value::Int(float(args, 0) as i32),
            StringToInt => Value::Int(leading_int(text(args, 0))),
            GetStringLength => Value::Int(text(args, 0).chars().count() as i32),
            GetSubString => {
                let skip = int(args, 1).max(0) as usize;
                let take = int(args, 2).max(0) as usize;
                string(
                    text(args, 0)
                        .chars()
                        .skip(skip)
                        .take(take)
                        .collect::<String>(),
                )
            }
            GetStringLeft => string(
                text(args, 0)
                    .chars()
                    .take(int(args, 1).max(0) as usize)
                    .collect::<String>(),
            ),
            GetStringRight => {
                let chars: Vec<char> = text(args, 0).chars().collect();
                let take = (int(args, 1).max(0) as usize).min(chars.len());
                string(chars[chars.len() - take..].iter().collect::<String>())
            }
            Vector => Value::Vector([float(args, 0), float(args, 1), float(args, 2)]),
            VectorMagnitude => Value::Float(distance(vector(args, 0), [0.0; 3])),
            // A zero vector stays zero.
            VectorNormalize => {
                let v = vector(args, 0);
                let length = distance(v, [0.0; 3]);
                Value::Vector(if length > 0.0 {
                    v.map(|axis| axis / length)
                } else {
                    v
                })
            }
            Abs => Value::Int(int(args, 0).wrapping_abs()),
            Fabs => Value::Float(float(args, 0).abs()),
            Maths(maths) => Value::Float(maths.of(float(args, 0), float(args, 1))),
            // A–Z and a–z alone, byte by byte (`CExoString::UpperCase`,
            // `LowerCase`).
            GetStringUpperCase => string(text(args, 0).to_ascii_uppercase()),
            GetStringLowerCase => string(text(args, 0).to_ascii_lowercase()),
            InsertString => string(inserted(text(args, 0), text(args, 1), int(args, 2))),
            StringToFloat => Value::Float(leading_float(text(args, 0))),
            IntToHexString => string(format!("0x{:08x}", int(args, 0) as u32)),
            SendMessageToPC => {
                let said = text(args, 1).to_string();
                self.trace(&format!("  tells {}: {said:?}", name(object(args, 0))));
                self.tell(Some(object(args, 0)), Notice::Said(said))
            }
            // To the message log of the player whose character it is, and
            // only when not "broadcast": the executables' `bBroadcastToFaction`
            // (TRUE when left out) sends nothing at all; not a player's
            // character, nothing either. No line floats over it.
            FloatingTextStrRefOnCreature | FloatingTextStringOnCreature => {
                let over = object(args, 1);
                let alone = args.get(2).is_some_and(|_| int(args, 2) == 0);
                if !(alone && self.character(over).is_some() && self.is_pc(over)) {
                    return Value::Int(0);
                }
                let notice = match bound {
                    FloatingTextStrRefOnCreature => Notice::Line(int(args, 0) as u32),
                    _ => Notice::Said(text(args, 0).to_string()),
                };
                self.tell(Some(over), notice)
            }
            OpenStore => self.open_store(
                object(args, 0),
                object(args, 1),
                [int(args, 2), int(args, 3)],
            ),
            // TSL's workbench (`script::workbench`), when its item
            // creation is not disabled. Upgrading is offered too unless it
            // is disabled. The table is the one a script names, else the
            // bench's own. The maker is the character the player controls
            // (`acting_for_screen`), because TSL's panel reads
            // `GetPlayerCreature()`. The benches' scripts pass
            // `GetFirstPC()`, the main character, and kjk does not use it.
            // TSL takes the breakdown yield from the creature the script
            // passes, and kjk takes it from the maker.
            ShowUpgradeScreen | ShowChemicalUpgradeScreen
                if bound == ShowChemicalUpgradeScreen || (args.len() > 1 && int(args, 2) == 0) =>
            {
                let lab = bound == ShowChemicalUpgradeScreen;
                let maker = self.acting_for_screen();
                let list = match lab {
                    true => crate::inventory::workshop::LAB.to_string(),
                    false => text(args, 4).to_ascii_lowercase(),
                };
                let bench = crate::action::Workbench {
                    list,
                    lab,
                    maker: maker.0,
                };
                let item = Some(object(args, 0)).filter(|item| !lab && *item != ObjectId::INVALID);
                let screen =
                    self.state
                        .bench(&bench, item.map(|item| item.0), !lab && int(args, 3) == 0);
                self.bench_up();
                self.tell(None, Notice::Show(screen))
            }
            ShowUpgradeScreen | ShowChemicalUpgradeScreen => {
                let item = object(args, 0);
                let item = (item != ObjectId::INVALID).then_some(item.0);
                self.bench_up();
                self.tell(None, Notice::Show(Screen::Upgrade { item }))
            }
            ShowLevelUpGUI => self.tell(None, Notice::Show(Screen::LevelUp)),
            // The galaxy map (`script::state::Galaxy`): the planets scripts
            // offer, and the one a player picked to travel to. A planet no
            // row can be still opens it, on none (`Screen::GalaxyMap`).
            ShowGalaxyMap => {
                let planet = u8::try_from(int(args, 0)).ok();
                self.state.galaxy.current = planet;
                let shown = self.state.galaxy.shown(planet);
                self.tell(None, Notice::Show(shown))
            }
            SetPlanetSelectable | SetPlanetAvailable => {
                if let Ok(planet) = u8::try_from(int(args, 0)) {
                    let galaxy = &mut self.state.galaxy;
                    let set = match bound {
                        SetPlanetSelectable => &mut galaxy.selectable,
                        _ => &mut galaxy.available,
                    };
                    if int(args, 1) != 0 {
                        set.insert(planet);
                    } else {
                        set.remove(&planet);
                    }
                }
                Value::Int(0)
            }
            GetPlanetSelectable | GetPlanetAvailable => {
                let galaxy = &self.state.galaxy;
                let set = match bound {
                    GetPlanetSelectable => &galaxy.selectable,
                    _ => &galaxy.available,
                };
                truth(u8::try_from(int(args, 0)).is_ok_and(|planet| set.contains(&planet)))
            }
            // The dialogue window's state: nothing kept here to reset.
            ResetDialogState => Value::Int(0),
            GetSelectedPlanet => Value::Int(self.state.galaxy.selected.map_or(-1, i32::from)),
            // Kept until a player closes it (`Action::ChooseParty`). The
            // forced are companions by number (KOTOR's twelve, 0 to 11);
            // TSL's fourth argument lets the player back out of it.
            ShowPartySelectionGUI => {
                let forced: Vec<u8> = [int(args, 1), int(args, 2)]
                    .into_iter()
                    .filter_map(|npc| u8::try_from(npc).ok())
                    .filter(|npc| usize::from(*npc) < crate::notice::NPCS)
                    .collect();
                self.state.party.selection = Some(super::party::Selection {
                    exit: key(text(args, 0)),
                    forced,
                    cancel: int(args, 3) != 0,
                });
                let good_evil = |id| {
                    super::influence::sheet(self.view, self.out, ObjectId(id))
                        .map(|sheet| sheet.good_evil)
                };
                let roster = self.state.party.roster(None, &self.state.items, &good_evil);
                self.tell(None, Notice::Show(Screen::PartySelection(roster)))
            }
            // For the party, one player at the table (I30 P20, R9); its end
            // script runs for the opponent named, else this caller.
            PlayPazaak => {
                let call = super::pazaak::Call {
                    deck: int(args, 0),
                    end_script: text(args, 1),
                    max_wager: int(args, 2),
                    tutorial: int(args, 3) != 0,
                };
                let opponent = object(args, 4);
                let runs_for = if view.thing(opponent).is_some() {
                    opponent
                } else {
                    caller
                };
                // Whoever asked for it plays, alone: the guest whose pick
                // or use led here, else the main character (I30 P8).
                let pc = self.state.talk.running.unwrap_or_else(|| {
                    self.main_characters()
                        .first()
                        .copied()
                        .unwrap_or(ObjectId::INVALID)
                });
                let player = self.state.talk.asker_of_running(pc).unwrap_or(pc);
                let players = (runs_for, player);
                if super::pazaak::start(self.library, self.state, &call, players) {
                    let talk = super::dialogue::running(&self.state.talk, &self.event);
                    super::pazaak::watch_begun(view, self.state, player, talk);
                    self.tell(Some(player), Notice::Show(Screen::Pazaak))
                } else {
                    self.trace("  no pazaak: its player plays a match already, or no decks");
                    Value::Int(0)
                }
            }
            GetLastPazaakResult => Value::Int(i32::from(self.state.pazaak_won)),
            // `SetAutoSavePending`: the game saves to its autosave, alone
            // ("only if we are in a single player game").
            DoSinglePlayerAutoSave if view.together() => Value::Int(0),
            DoSinglePlayerAutoSave => self.tell(None, Notice::AutoSave),
            ShowSwoopUpgradeScreen => self.tell(None, Notice::Show(Screen::SwoopUpgrade)),
            // The module's own, kept when its `Mod_OnPlrDeath` was raised.
            GetLastPlayerDied => Value::Object(
                self.state
                    .last
                    .get(&(MODULE.0, last::PLAYER_DIED))
                    .map_or(ObjectId::INVALID, |id| ObjectId(*id)),
            ),
            PopUpDeathGUIPanel => self.tell(Some(object(args, 0)), Notice::Show(Screen::Death)),
            DisplayMessageBox => self.tell(
                None,
                Notice::Show(Screen::MessageBox {
                    strref: int(args, 0),
                }),
            ),
            PlayMovie => {
                let movie = text(args, 0);
                self.trace(&format!("  plays the movie {movie}"));
                let screen = Screen::movie(movie);
                if screen.rolls_credits() {
                    self.state.credits_started = true;
                }
                self.tell(None, Notice::Show(screen))
            }
            // Seconds of wait and of ramp, then the colour; from as covered
            // as the screen is now.
            SetGlobalFadeOut | SetGlobalFadeIn => {
                let fade = *self.out.set_fade(
                    view,
                    (float(args, 0), float(args, 1)),
                    [2, 3, 4].map(|at| float(args, at)),
                    bound == SetGlobalFadeOut,
                );
                self.trace(&format!(
                    "  fades {} after {} ms over {} ms",
                    if fade.out { "out" } else { "in" },
                    fade.wait_ms,
                    fade.length_ms
                ));
                Value::Int(0)
            }
            // Only as the module begins: its fade in waits for a
            // conversation (`snapshot::WorldFadeIn`).
            HoldWorldFadeInForDialog => {
                use crate::snapshot::WorldFadeIn;
                if self.out.world_fade_in(view) == WorldFadeIn::AfterArrival {
                    self.out.world_fade_in = Some(WorldFadeIn::AtDialog);
                }
                Value::Int(0)
            }
            // The fade standing (the LevelLoad one, in a module's load
            // scripts) is lifted only by `SetGlobalFadeIn`.
            SetFadeUntilScript => {
                if let Some(fade) = self.out.fade(view) {
                    self.out.fade = Some(crate::snapshot::Fade {
                        locked: true,
                        ..fade
                    });
                }
                Value::Int(0)
            }
            // A `videoeffects.2da` row, on until disabled
            // (`snapshot::Snapshot::video_effect`).
            EnableVideoEffect => {
                let row = int(args, 0);
                self.trace(&format!("  video effect {row}"));
                if let Ok(row) = u16::try_from(row) {
                    self.out.video_effect = Some(Some(row));
                }
                Value::Int(0)
            }
            DisableVideoEffect => {
                self.out.video_effect = Some(None);
                Value::Int(0)
            }
            // The movies (`sMovie1` to `sMovie6`) play over the load.
            StartNewModule => {
                let (module, tag) = (key(text(args, 0)), text(args, 1));
                self.trace(&format!("  starts the module {module} at {tag:?}"));
                let movies: Vec<String> = (2..8)
                    .map(|at| text(args, at).to_string())
                    .filter(|movie| !movie.is_empty())
                    .collect();
                // A co-op race's run finishing holds it (and its movies) for
                // the others.
                if !super::minigame::leave(self, caller, (&module, tag), &movies) {
                    for movie in &movies {
                        let screen = Screen::movie(movie);
                        if screen.rolls_credits() {
                            self.state.credits_started = true;
                        }
                        self.tell(None, Notice::Show(screen));
                    }
                    self.out.new_module = Some(super::NewModule {
                        by: caller,
                        module,
                        tag: tag.to_string(),
                    });
                }
                Value::Int(0)
            }
            RoundsToSeconds
            | HoursToSeconds
            | TurnsToSeconds
            | AngleToVector
            | VectorToAngle
            | GetGameDifficulty
            | IsMoviePlaying
            | QueueMovie
            | PlayMovieQueue
            | SetInputClass
            | UnlockAllSongs
            | PauseGame
            | EnableRain
            | ShowDemoScreen
            | YavinHackDoorClose
            | SoundObjectGetPitchVariance
            | SoundObjectSetPosition
            | NoClicksFor
            | ActionBarkString
            | SetKeepStealthInDialog
            | DisplayFeedBackText
            | ShowTutorialWindow
            | DisableMap
            | SetDisableTransit
            | SetReturnStrref
            | ChangeObjectAppearance
            | DuplicateHeadAppearance
            | PlayOverlayAnimation
            | DisplayDatapad
            | CancelPostDialogCharacterSwitch => self.presentation_call(bound, caller, args),
            GetHasInventory
            | GetInventoryDisturbType
            | GetItemActivated
            | GetItemActivator
            | ChangeItemCost
            | AddToParty
            | RemoveFromParty
            | SetAvailableNPCId
            | PlayVisualAreaEffect
            | EffectBlasterDeflectionIncrease
            | EffectBlasterDeflectionDecrease
            | GetDamageDealtByType
            | GetMetaMagicFeat
            | GetSubScreenID
            | SetButtonMashCheck
            | GetButtonMashCheck
            | SetMusicVolume
            | GetCheatCode => self.rare_call(bound, caller, args),
            Print => {
                let message = args.iter().find_map(|arg| match arg {
                    Value::String(text) => Some(text.to_string()),
                    _ => None,
                });
                self.trace(&format!("  says {:?}", message.unwrap_or_else(String::new)));
                Value::Int(0)
            }
        }
    }

    /// `OpenStore`: `player` trades with `store` (its markup and markdown
    /// raised by `bonus`), the store's `OnOpenStore` runs, and its screen
    /// opens for that player. Nothing for what is not a store or a player.
    fn open_store(&mut self, store: ObjectId, player: ObjectId, bonus: [i32; 2]) -> Value {
        // A guest who clicked the merchant trades: the store opens for the
        // body that asked, not for the host's character speaking (I30 P8).
        let asked = self.state.talk.asker_of_running(player);
        // The host's character and the companion it leads with are one
        // player. The store opens for the body the first seat acts through,
        // because its screen and its trades are that body's. Larrim's store
        // on Taris opens a moment after his conversation ends
        // (`k_ptar_larrimsto`), for the PC speaker, which is then the main
        // character, while a companion may lead.
        let [pc, acting] = self.view.host(&self.state.party);
        let ours = asked.is_some() || player == acting || self.main_characters().contains(&player);
        let player = asked.unwrap_or(if player == pc { acting } else { player });
        let terms = self.instance(store).and_then(|facts| facts.store);
        let Some(terms) = terms.filter(|_| ours) else {
            self.trace(&format!("  no store {} for {}", name(store), name(player)));
            return Value::Int(0);
        };
        self.state
            .open_trade(player.0, store.0, terms, (bonus[0], bonus[1]));
        if let Some(script) = self.view.hook(store, Hook::OpenStore) {
            self.state.pending.push_back(Pending::new(&script, store));
        }
        self.tell(
            Some(player),
            Notice::Show(Screen::Store {
                store: store.0,
                markup: bonus[0],
                markdown: bonus[1],
            }),
        )
    }

    /// The upgrade bench (or the lab station) shown: both games pause while
    /// it is up, so what this run defers from now on waits until the first
    /// seat closes it (`Action::ScreenClosed`, `State::bench_closed`).
    fn bench_up(&mut self) {
        self.state.bench_up.get_or_insert(self.view.now_ms);
        self.benched = true;
    }

    /// Something for one character's player, or (none) every player's.
    pub(super) fn tell(&mut self, to: Option<ObjectId>, notice: Notice) -> Value {
        self.out.notices.push((to, notice));
        Value::Int(0)
    }

    /// `ExecuteScript`: `script` from its start for `caller`, nested, its
    /// `GetRunScriptVar` `script_var`.
    fn execute(&mut self, script: &str, caller: ObjectId, script_var: i32) {
        let library = self.library;
        let Some(program) = self.report.program(library, script) else {
            return;
        };
        if self.depth >= MOST_NESTED {
            self.report
                .faults
                .push(format!("{script}: nested too deep"));
            return;
        }
        counted(&mut self.report.runs, script);
        self.trace_run(script, caller, false);
        let mut nested = Engine {
            library,
            view: self.view,
            state: &mut *self.state,
            rng: &mut *self.rng,
            report: &mut *self.report,
            out: &mut *self.out,
            book: self.book,
            iterators: &mut *self.iterators,
            spell: self.spell,
            script,
            event: Event {
                script_var,
                ..self.event.clone()
            },
            depth: self.depth + 1,
            benched: self.benched,
            failed: Vec::new(),
            walk: None,
        };
        let outcome = vm::run(program, library.routines(), caller, &mut nested);
        finish(self.report, script, outcome);
    }
}

/// The distance between two points (metres).
pub fn distance(a: [f32; 3], b: [f32; 3]) -> f32 {
    let d: [f32; 3] = std::array::from_fn(|i| a[i] - b[i]);
    (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt()
}

/// `StringToInt`: an optional sign and the digits that lead, else 0.
/// `sString` put into `sDestination` before its character `nPosition`, as
/// `CExoString::Insert` does it: the destination unchanged when either is
/// empty or the position is below 0 or not inside it (at its end too: the
/// executables append nothing there).
/// The feats `ActionUseFeat` uses (the executables' `UseFeat` attacks):
/// every rank of Critical Strike, Flurry, Power Attack, Power Blast, Rapid
/// Shot and Sniper Shot, and Master Flurry; TSL's Shield Breaker too.
fn attack_feat(feat: u16, tsl: bool) -> bool {
    use crate::combat::sheet::feats;
    [
        &feats::CRITICAL_STRIKE[..],
        &feats::FLURRY,
        &feats::POWER_ATTACK,
        &feats::POWER_BLAST,
        &feats::RAPID_SHOT,
        &feats::SNIPER_SHOT,
        &[feats::MASTER_FLURRY],
    ]
    .concat()
    .contains(&feat)
        || (tsl && feat == feats::SHIELD_BREAKER)
}

pub fn inserted(destination: &str, string: &str, position: i32) -> String {
    let chars: Vec<char> = destination.chars().collect();
    match usize::try_from(position) {
        Ok(at) if at < chars.len() && !string.is_empty() => {
            let (before, after) = chars.split_at(at);
            before
                .iter()
                .copied()
                .chain(string.chars())
                .chain(after.iter().copied())
                .collect()
        }
        _ => destination.to_string(),
    }
}

/// What C's `atof` reads from the start of `text`, rounded to an `f32` (as
/// `StringToFloat` pushes it): blanks skipped, a sign, digits with a point
/// and an exponent, or `inf`/`infinity`/`nan` (any case); 0 when nothing
/// reads. [Hexadecimal floats, which `atof` reads too, read as their
/// leading 0.]
pub fn leading_float(text: &str) -> f32 {
    let text = text.trim_start_matches([' ', '\t', '\n', '\r', '\x0b', '\x0c']);
    let (negative, body) = match text.as_bytes().first() {
        Some(b'-') => (true, &text[1..]),
        Some(b'+') => (false, &text[1..]),
        _ => (false, text),
    };
    let lower = body.to_ascii_lowercase();
    let value = if lower.starts_with("inf") {
        f64::INFINITY
    } else if lower.starts_with("nan") {
        f64::NAN
    } else {
        let bytes = body.as_bytes();
        let digits = |from: usize| {
            bytes[from..]
                .iter()
                .take_while(|byte| byte.is_ascii_digit())
                .count()
        };
        let whole = digits(0);
        let mut end = whole;
        let mut any = whole > 0;
        if bytes.get(end) == Some(&b'.') {
            let fraction = digits(end + 1);
            any |= fraction > 0;
            end += 1 + fraction;
        }
        if !any {
            return 0.0;
        }
        if matches!(bytes.get(end), Some(b'e' | b'E')) {
            let sign = usize::from(matches!(bytes.get(end + 1), Some(b'+' | b'-')));
            let power = digits(end + 1 + sign);
            if power > 0 {
                end += 1 + sign + power;
            }
        }
        body[..end].parse::<f64>().unwrap_or(0.0)
    };
    let value = value as f32;
    if negative { -value } else { value }
}

fn leading_int(text: &str) -> i32 {
    let text = text.trim_start();
    let (sign, digits) = match text.strip_prefix('-') {
        Some(rest) => (-1, rest),
        None => (1, text.strip_prefix('+').unwrap_or(text)),
    };
    let end = digits
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(digits.len());
    digits[..end].parse::<i32>().map_or(0, |v| sign * v)
}

impl Engine<'_> {
    /// The item routines (I19, `script::items`). Equipping, giving and
    /// taking happen at once rather than queued (KOTOR's take no time).
    fn item_call(&mut self, bound: Bound, caller: ObjectId, args: &[Value]) -> Value {
        use Bound::*;
        let view = self.view;
        let catalog = self.library.items();
        let item = object(args, 0);
        fn facts<'a>(
            state: &'a State,
            catalog: &'a inventory::Catalog,
            item: ObjectId,
        ) -> Option<&'a inventory::ItemFacts> {
            state
                .items
                .get(&item.0)
                .and_then(|item| state.item_facts(catalog, &item.template))
        }
        let purse = |who: ObjectId| {
            view.thing(who)
                .and_then(|thing| thing.character)
                .map(|_| items::holder(view, &self.state.party, who))
        };
        match bound {
            // A component or chemical made on a creature is a count, no
            // item (`State::pool_carried`). An object that is not there (the
            // object of a tag no object of the area has) gets nothing, and
            // the call gives `OBJECT_INVALID`. KOTOR 2's Akkere stocks
            // `store_adum001`, a tag no store of Dantooine has, and that
            // item was made held by no one.
            CreateItemOnObject => {
                let on = object(args, 1);
                if !self.exists(on) {
                    return Value::Object(ObjectId::INVALID);
                }
                let holder = items::holder(view, &self.state.party, on);
                let stack = int(args, 2).clamp(1, i32::from(u16::MAX)) as u16;
                let mut made =
                    self.state
                        .make_item(catalog, &resref(text(args, 0)), holder, stack, None);
                if self.is_creature(on) {
                    self.pool(holder);
                    made = made.filter(|made| self.state.items.contains_key(&made.0));
                    if made.is_none() {
                        return Value::Object(ObjectId::INVALID);
                    }
                }
                match made {
                    // TSL's fourth argument hides it; K1 has none.
                    Some(made) => {
                        if self.is_pc(on) && int(args, 3) == 0 {
                            self.received(made);
                        }
                        if holder == inventory::PARTY {
                            self.mirror_pc_gear(catalog, made);
                        }
                    }
                    None => self.trace(&format!("  no item template {:?}", text(args, 0))),
                }
                Value::Object(made.unwrap_or(ObjectId::INVALID))
            }
            // An object of the area, lying where the location is (Taris's
            // duel: Duncan's dropped pistol), drawn there (`Goods::floor`)
            // until a script destroys or takes it.
            CreateItemOnFloor => {
                let module = &view.module.name;
                let made = self.place(args, 1).and_then(|place| {
                    self.state
                        .lay_item(catalog, &resref(text(args, 0)), module, place)
                });
                if made.is_none() {
                    self.trace(&format!("  no item template {:?}", text(args, 0)));
                }
                maybe(made)
            }
            // In a multi-PC session a slot empty on the protagonist or on a
            // guest's character also looks at the others' worn plot items
            // and disguises (`worn_beside`), so a key, mask or disguise
            // check passes for whoever wears it. The item is the one worn:
            // nothing is copied.
            GetItemInSlot => {
                let who = object(args, 1);
                let found = u8::try_from(int(args, 0)).ok().and_then(|slot| {
                    self.state.in_slot(who.0, slot).or_else(|| {
                        self.worn_beside(who).into_iter().find_map(|other| {
                            self.state.in_slot(other.0, slot).filter(|item| {
                                self.state.items.get(&item.0).is_some_and(|held| {
                                    held.plot
                                        || self
                                            .state
                                            .item_facts(catalog, &held.template)
                                            .is_some_and(|facts| facts.gear.disguise.is_some())
                                })
                            })
                        })
                    })
                });
                Value::Object(found.unwrap_or(ObjectId::INVALID))
            }
            GetFirstItemInInventory => {
                let carried = self
                    .state
                    .carried(items::holder(view, &self.state.party, item));
                self.first(caller, walk::INVENTORY, carried)
            }
            GetNextItemInInventory => self.next(caller, walk::INVENTORY),
            GetItemPossessedBy => {
                let who = item;
                let tag = key(text(args, 1));
                let holder = items::holder(view, &self.state.party, who);
                let tagged = |(_, held): &(u32, &inventory::Item)| {
                    self.state
                        .item_facts(catalog, &held.template)
                        .is_some_and(|facts| facts.tag == tag)
                };
                let items = &self.state.items;
                // Its own (worn or carried), or its holder's carried (the
                // party's, for a guest's character too): the first by id.
                // Else, in a multi-PC session, what the protagonist or the
                // guests' characters wear (`worn_beside`).
                let own = items.held_by(who.0).find(tagged);
                let carried = items
                    .held_by(holder)
                    .filter(|(_, held)| held.slot.is_none())
                    .find(tagged);
                let found = own
                    .into_iter()
                    .chain(carried)
                    .map(|(id, _)| id)
                    .min()
                    .or_else(|| {
                        (self.worn_beside(who).into_iter())
                            .filter_map(|other| items.held_by(other.0).find(tagged))
                            .map(|(id, _)| id)
                            .min()
                    });
                Value::Object(found.map_or(ObjectId::INVALID, ObjectId))
            }
            GetItemPossessor => Value::Object(possessor(self.state, view, item)),
            // Whether the item is a weapon that shoots (a blaster, a
            // rifle, a heavy weapon).
            GetWeaponRanged => truth(
                facts(self.state, catalog, item)
                    .and_then(|facts| facts.weapon)
                    .is_some_and(|weapon| weapon.delivery.ranged()),
            ),
            GetBaseItemType => Value::Int(facts(self.state, catalog, item).map_or_else(
                || self.library.constant("BASE_ITEM_INVALID").unwrap_or(256),
                |facts| i32::from(facts.base_item),
            )),
            // An `itempropdef.2da` row in force on it, its upgrades fitted
            // with theirs.
            GetItemHasItemProperty => truth(
                self.state
                    .items
                    .get(&item.0)
                    .zip(facts(self.state, catalog, item))
                    .zip(u8::try_from(int(args, 1)).ok())
                    .is_some_and(|((held, facts), row)| {
                        facts
                            .fitted(held.upgrades, &held.fitted, catalog, &self.state.known)
                            .has_row(row)
                    }),
            ),
            GetItemStackSize | GetNumStackedItems => Value::Int(
                self.state
                    .items
                    .get(&item.0)
                    .map_or(0, |held| i32::from(held.stack)),
            ),
            // A player's character's stack grown is an item received, cut
            // items lost.
            SetItemStackSize => {
                let most = facts(self.state, catalog, item).map_or(1, |facts| facts.stacking);
                let told = self.pc_holds(item);
                let stack = int(args, 1).clamp(1, i32::from(most)) as u16;
                let was = self
                    .state
                    .items
                    .get_mut(&item.0)
                    .map(|mut held| std::mem::replace(&mut held.stack, stack));
                match was.map(|was| stack.cmp(&was)) {
                    Some(Ordering::Greater) if told => self.received(item),
                    Some(Ordering::Less) if told => self.out.statuses.push(StatusKind::Lost),
                    _ => {}
                }
                Value::Int(0)
            }
            GetItemCharges => Value::Int(
                self.state
                    .items
                    .get(&item.0)
                    .map_or(0, |held| i32::from(held.charges)),
            ),
            SetItemCharges => {
                if let Some(mut held) = self.state.items.get_mut(&item.0) {
                    held.charges = int(args, 1).clamp(0, 255) as u8;
                }
                Value::Int(0)
            }
            // An item goes at once; anything else after its delay, a
            // creature or placeable then fading out unless asked not to.
            DestroyObject => {
                if self.state.items.contains_key(&item.0) {
                    if self.pc_holds(item) {
                        self.out.statuses.push(StatusKind::Lost);
                    }
                    self.state.destroy_item(self.out, item);
                } else if let Some(thing) = view.thing(item).filter(|thing| {
                    !(thing.character.is_some() && self.state.kept.contains(&item.0))
                        && !view.party.contains(&item)
                        && self.state.party.switched_body() != Some(item.0)
                }) {
                    // A creature `SetIsDestroyable(FALSE)` keeps is not
                    // destroyed: TSL's `CSWSCreature::EventHandler` passes
                    // the destroy event over for one not destroyable
                    // (506OND's `a_end_game` destroys Tobin's body, then
                    // raises him for Kreia's scene) [verify in K1's exe].
                    // Nor is a main character, as the Aurora engines
                    // never destroy one: Gadon's night in the Bek base
                    // (`k_ptar_racecs0`) destroys party members 1 and 2,
                    // the main character among them while a companion
                    // leads.
                    // Nor is the character the first seat is switched to,
                    // the main character meanwhile.
                    let ms = seconds_ms(float(args, 1));
                    self.keep_lent(item);
                    if ms == 0 {
                        self.out.destroyed.push(item);
                        self.carry_off(item);
                    }
                    self.out.changes.push(Change::Destroy {
                        who: item,
                        ms,
                        going: destroy_going(
                            thing.kind,
                            int(args, 2) != 0,
                            float(args, 3),
                            self.book,
                        ),
                    });
                }
                Value::Int(0)
            }
            // One of a stack is worn, the rest left carried (KOTOR stacks
            // like weapons: Calo Nord's two heavy blasters are one stack his
            // scene equips twice, right hand then left).
            ActionEquipItem => {
                let slot = u8::try_from(int(args, 1))
                    .ok()
                    .filter(|&slot| !(in_hand(slot) && super::grappled(view, caller)));
                if let Some(slot) = slot
                    && let Some(item) = self.state.one_of(item)
                {
                    let back = items::holder(view, &self.state.party, caller);
                    self.state
                        .equip(catalog, self.out, item, caller.0, slot, back);
                    super::forfeit_equip(self.library, view, self.state, caller, (item.0, slot));
                    // A weapon a script puts in the hand of a party member
                    // taking part in a conversation is out for the rest of
                    // that conversation (Dantooine's training spar,
                    // `k_pdan_cut01`). The executables never put a weapon
                    // away. kjk puts a party member's away in a conversation
                    // (`Arms::at_rest`), and this keeps that rule from hiding
                    // the weapon the scene asked for without changing
                    // `saber.on` or blocking `light_cutscene_sabers`.
                    use crate::inventory::slots;
                    let host = view.host(&self.state.party);
                    let hand = matches!(slot, slots::RIGHT_WEAPON | slots::LEFT_WEAPON);
                    if hand
                        && self.state.items.get(&item.0).map(|held| held.slot) == Some(Some(slot))
                        && self.character(caller).is_some_and(|c| c.party)
                        && self.state.talk.with(caller, host).is_some()
                    {
                        self.out.changes.push(Change::HoldWeapon { who: caller });
                    }
                }
                Value::Int(0)
            }
            ActionUnequipItem => {
                let worn_in_hand = (self.state.items.get(&item.0))
                    .and_then(|held| held.slot)
                    .is_some_and(in_hand);
                if !(worn_in_hand && super::grappled(view, caller)) {
                    let to = items::holder(view, &self.state.party, caller);
                    self.state.stow(catalog, self.out, item, to);
                }
                Value::Int(0)
            }
            // Taken from a player's character: items lost.
            ActionTakeItem => {
                let to = items::holder(view, &self.state.party, caller);
                let from = self.state.items.get(&item.0).map(|held| held.holder);
                let lost = self.pc_holds(item) && !self.is_pc(caller);
                self.state.carry(self.out, item, to);
                let moved = self.state.items.get(&item.0).map(|held| held.holder) != from;
                if lost && moved {
                    self.out.statuses.push(StatusKind::Lost);
                }
                if moved && self.is_creature(caller) {
                    self.pool(to);
                }
                Value::Int(0)
            }
            // Given a player's character: an item received (a component or
            // chemical: a count).
            ActionGiveItem | GiveItem => {
                let receiver = object(args, 1);
                let had = self.pc_holds(item);
                let to = items::holder(view, &self.state.party, receiver);
                self.state.carry(self.out, item, to);
                if self.is_creature(receiver) {
                    self.pool(to);
                }
                if self.is_pc(receiver) && !had && self.pc_holds(item) {
                    self.received(item);
                }
                if to == inventory::PARTY && !had {
                    self.mirror_pc_gear(catalog, item);
                }
                Value::Int(0)
            }
            // A character's gold: the party's for a member, else its own
            // (left with its remains); nothing else carries any.
            GetGold => Value::Int(purse(item).map_or(0, |holder| self.state.gold_of(holder))),
            // A player's character's credits moved are told by how many.
            GiveGoldToCreature => {
                if let Some(holder) = purse(item) {
                    let given = self.state.add_gold(holder, int(args, 1).max(0));
                    if given != 0 && self.is_pc(item) {
                        self.out.statuses.push(StatusKind::Credits(given));
                    }
                }
                Value::Int(0)
            }
            TakeGoldFromCreature => {
                let from = object(args, 1);
                if let Some(holder) = purse(from) {
                    let taken = self.state.add_gold(holder, -int(args, 0).max(0));
                    if taken != 0 && self.is_pc(from) {
                        self.out.statuses.push(StatusKind::Credits(taken));
                    }
                }
                Value::Int(0)
            }
            // An item's flag, or a character's (its sheet's `PLOT`: no
            // damage at all; a scene's creature made mortal when it acts).
            // `CSWSItem::GetCost`: a plot item 0, any other its cost (by its
            // base item's `ChangeItemCost` multiplier), at least 1 (stack,
            // identification and properties no part).
            // [The executables read the cost from the UTI's `AddCost`; kjk's
            // catalogue keeps `Cost`, as its stores price by: verify.]
            GetGoldPieceValue => Value::Int(match self.state.items.get(&item.0) {
                Some(held) if held.plot => 0,
                Some(_) => facts(self.state, catalog, item).map_or(1, |facts| {
                    i32::try_from(self.state.value(facts))
                        .unwrap_or(i32::MAX)
                        .max(1)
                }),
                None => 0,
            }),
            // A door's or placeable's is its template's `Plot`: the Vulkar
            // garage's "open all security doors" (`k_ptar_unlockdrs`) passes
            // over the plot doors to Kandon's bay (#226).
            GetPlotFlag => truth(match self.state.items.get(&item.0) {
                Some(held) => held.plot,
                None => match self.character(item) {
                    Some(c) => self.out.sheet(item, c.worn).flags & flags::PLOT != 0,
                    None => view.facts(item).is_some_and(|facts| facts.toughness.plot),
                },
            }),
            SetPlotFlag => {
                if let Some(mut held) = self.state.items.get_mut(&item.0) {
                    held.plot = int(args, 1) != 0;
                } else if let Some(c) = self.character(item) {
                    let mut sheet = self.out.sheet(item, c.worn);
                    if int(args, 1) != 0 {
                        sheet.flags |= flags::PLOT;
                    } else {
                        sheet.flags &= !flags::PLOT;
                    }
                    self.out.changes.push(Change::Sheet { who: item, sheet });
                }
                Value::Int(0)
            }
            GetIdentified => truth(
                self.state
                    .items
                    .get(&item.0)
                    .is_some_and(|held| held.identified),
            ),
            SetIdentified => {
                if let Some(mut held) = self.state.items.get_mut(&item.0) {
                    held.identified = int(args, 1) != 0;
                }
                Value::Int(0)
            }
            // An item no one may put on (a player's equip refused); one worn
            // stays worn [verify: whether the exe takes it off]. Leaving
            // Taris's tar_m02ae makes the Sith armour so (its client-leave
            // script).
            SetItemNonEquippable => {
                if let Some(mut held) = self.state.items.get_mut(&item.0) {
                    held.non_equippable = int(args, 1) != 0;
                }
                Value::Int(0)
            }
            _ => Value::Int(0),
        }
    }
}

impl Engine<'_> {
    /// Object `id`'s facts (its instance's), those scripts made this step
    /// counted: they stand in the world from the step's end, but a script
    /// may use one at once (`GetTag`, `AddPartyMember`).
    /// A player's persona (`persona`), by its own character.
    fn persona(&self, id: ObjectId) -> Option<&crate::persona::Persona> {
        self.view.thing(id)?.persona.as_ref()
    }

    pub(super) fn instance(&self, id: ObjectId) -> Option<&crate::module::ObjectData> {
        match self.view.thing(id) {
            Some(_) => self.view.facts(id),
            None => self
                .out
                .made
                .iter()
                .find(|made| made.id == id)
                .map(|made| made.facts.as_ref()),
        }
    }

    /// Whether `id` is an object of the world, those made this step counted.
    fn exists(&self, id: ObjectId) -> bool {
        (self.view.thing(id).is_some() || self.out.made.iter().any(|made| made.id == id))
            && !self.out.deleted.contains(&id)
            && !self.out.destroyed.contains(&id)
    }

    /// Whether a script destroyed `id` this step (`DestroyObject` with no
    /// delay): it goes as the step's changes apply.
    pub(super) fn destroyed(&self, id: ObjectId) -> bool {
        self.out
            .changes
            .iter()
            .any(|change| matches!(change, Change::Destroy { who, ms: 0, .. } if *who == id))
    }

    /// Companion creature `gone`, made from the party table and out of the
    /// party, destroyed: what it wore when the table last kept it, and a
    /// script has since given to a creature outside the party, goes back
    /// into the table as a copy on it (worn in its slot, `party::Kept`), so
    /// the next one made of the table wears it. The executable's party
    /// table keeps its own copy of a companion, which a creature made from
    /// it never changes unless it is kept again. K1's Star Forge gives the
    /// armour of the Carth it makes to the copy of him that meets the
    /// player, then destroys that Carth; the ceremony's Carth still wears
    /// it. An item the player took (the party's, a party member's) or put
    /// in a container stays where it is: the player owns it once.
    fn keep_lent(&mut self, gone: ObjectId) {
        if view_in_party(self.view, gone) {
            return;
        }
        let Some(slot) =
            (self.state.party.available.values()).find(|slot| slot.object == Some(gone.0))
        else {
            return;
        };
        let Some(mut worn) = slot.kept.as_ref().and_then(|kept| kept.worn) else {
            return;
        };
        let mut changed = false;
        for (at, item) in worn.iter_mut().enumerate() {
            let Some(holder) = self.state.items.get(item).map(|held| held.holder) else {
                continue;
            };
            let outsider = holder != gone.0
                && holder != crate::inventory::PARTY
                && self.is_creature(ObjectId(holder))
                && !view_in_party(self.view, ObjectId(holder))
                && !self.is_pc(ObjectId(holder));
            if outsider
                && let Some(copy) = (self.state).copy_item(*item, gone.0, u8::try_from(at).ok())
            {
                *item = copy;
                changed = true;
            }
        }
        if !changed {
            return;
        }
        let slot =
            (self.state.party.available.values_mut()).find(|slot| slot.object == Some(gone.0));
        if let Some(kept) = slot.and_then(|slot| slot.kept.as_mut()) {
            kept.worn = Some(worn);
        }
    }

    /// Whether `id` is a creature (one made this step too).
    fn is_creature(&self, id: ObjectId) -> bool {
        self.view
            .thing(id)
            .is_some_and(|thing| thing.character.is_some())
            || self
                .out
                .made
                .iter()
                .any(|made| made.id == id && made.facts.kind == crate::module::ObjectKind::Creature)
    }

    /// What creature holder `holder` (the party's, or a creature's) has
    /// just received counted as TSL's inventory counts it
    /// (`State::pool_carried`): the party's gains told to every player.
    fn pool(&mut self, holder: u32) {
        let gained = self.state.pool_carried(self.library, holder);
        for notice in gained.told() {
            self.out.notices.push((None, notice));
        }
    }

    /// A creature of `template` made at `at` facing `yaw`, stocked with its
    /// items: in the world from the end of the step (its spawn script runs
    /// the next), its id the step's next.
    fn make(&mut self, template: &str, at: [f32; 3], yaw: f32) -> Option<ObjectId> {
        super::make(self.library, self.state, self.out, template, at, yaw)
    }

    /// The main characters `GetFirstPC` and `GetNextPC` walk (`View::main_characters`):
    /// the main character of each seat, in seat order. A main character is
    /// the character the story is about. While a script has switched the
    /// first seat to a companion (`SwitchPlayerCharacter`), that companion is
    /// the first seat's main character. A companion that the first seat only
    /// leads is not a main character, and neither is a companion a guest
    /// drives. `is_pc` is the question that includes them.
    fn main_characters(&self) -> Vec<ObjectId> {
        self.view.main_characters(&self.state.party)
    }

    /// Every seat's main character followed by the current party companions
    /// (deduplicated, preserving order) for `GetFirstPC` / `GetNextPC`.
    fn pcs(&self) -> Vec<ObjectId> {
        let mut out = self.main_characters();
        for creature in self.state.party.creatures() {
            let id = ObjectId(creature);
            if !out.contains(&id) {
                out.push(id);
            }
        }
        out
    }

    /// While a companion leads, this is that companion and not the main
    /// character that `main_characters` gives.
    fn first_seat_character(&self) -> Option<ObjectId> {
        crate::world::lent(&self.state.party)
            .map(|body| ObjectId(body.0))
            .or_else(|| self.main_characters().first().copied())
    }

    /// The companion leading the party, if one does: the one whose guest's
    /// act this run answers (`Event::leads`), else the one made leader
    /// (`world::lent`).
    fn leading(&self) -> Option<ObjectId> {
        self.event
            .leads
            .or_else(|| crate::world::lent(&self.state.party).map(|body| ObjectId(body.0)))
    }

    /// The character whose skills a skill routine on `id` reads. In a
    /// conversation's script that is `id` itself, unless `id` is the
    /// conversation's PC (`GetPCSpeaker`) or the party's leader
    /// (`GetPartyMemberByIndex(0)`) and another seat's body uses the
    /// conversation (`Talk::user`). Then it is that body. In KOTOR both
    /// name the character its player controls, the one that used the
    /// terminal or started the talk. In co-op the scripts' PC stays the
    /// host's character (`View::pc_for`), while a guest's companion that
    /// slices a computer or persuades someone does it with its own skills
    /// (K1's `k_con_com32` reads `GetPartyMemberByIndex(0)`, its
    /// `k_con_perseasy` and `k_con_repair` read `GetPCSpeaker()`).
    pub(super) fn skilled(&self, id: ObjectId) -> ObjectId {
        let talk = &self.state.talk;
        let Some(user) = talk.user.filter(|_| talk.current.is_some()) else {
            return id;
        };
        let stands_in = talk.running == Some(id) || self.party().first() == Some(&id);
        if stands_in
            && user != id
            && (self.view.seat_of(user).is_some() || self.view.co_pc(user).is_some())
        {
            user
        } else {
            id
        }
    }

    /// The character whose feats, abilities and powers a script on `id`
    /// reads. In a multi-PC session it is the character that uses the
    /// conversation, as for a skill (`skilled`), because a guest talks as
    /// their own character. In any other session it is `id` itself: a guest
    /// there plays the host's companion, and the story asks about its
    /// protagonist.
    pub(super) fn speaks_for(&self, id: ObjectId) -> ObjectId {
        if self.view.multi_pc {
            self.skilled(id)
        } else {
            id
        }
    }

    /// The body that uses the conversation running (`Talk::user`), when a
    /// seat plays that body.
    fn seated_user(&self) -> Option<ObjectId> {
        let talk = &self.state.talk;
        talk.user
            .filter(|user| talk.current.is_some() && self.view.seat_of(*user).is_some())
    }

    /// The character that acts for a screen a script opens, such as TSL's
    /// workbench. KOTOR opens such a screen for the character its player
    /// controls, whatever creature the script passes. The answer is
    /// looked for in this order:
    /// 1. While a conversation runs, the body that uses it, when a seat
    ///    plays that body (`seated_user`). A guest who opens a bench through
    ///    its conversation gets the guest's own character.
    /// 2. The companion a guest drives whose own act raised the event this
    ///    run answers (`Event::leads`), such as a bench it used.
    /// 3. The body the first seat acts through (`View::host`). That is the
    ///    companion leading, while one leads and the first seat is played,
    ///    else the main character.
    ///
    /// `open_store` answers a close question its own way. It follows the
    /// asker of a conversation that is ending too, and it moves a store
    /// only from the main character to the body acting.
    fn acting_for_screen(&self) -> ObjectId {
        let [_, acting] = self.view.host(&self.state.party);
        self.seated_user().or(self.event.leads).unwrap_or(acting)
    }

    /// Whether `id` is a player's character: a PC, a guest's character in
    /// the area, the companion leading in its player's hands (`leading`), or
    /// the one a guest drives into or out of the trigger this run is for
    /// (`Event::guest`; `GetIsPC`).
    pub(super) fn is_pc(&self, id: ObjectId) -> bool {
        self.main_characters().contains(&id)
            || self.view.co_pc(id).is_some()
            || self.leading() == Some(id)
            || self.event.guest == Some(id)
    }

    /// Whether what a script does to `who` reaches the guests' characters
    /// too: `who` is the protagonist of a multi-PC session.
    pub(super) fn mirrors_to_guests(&self, who: ObjectId) -> bool {
        self.view.multi_pc && self.view.party.first() == Some(&who)
    }

    /// The other player characters whose worn items a check of `who`'s
    /// looks at when `who` lacks one (`GetItemInSlot`,
    /// `GetItemPossessedBy`), in a multi-PC session: for the protagonist the
    /// guests' characters in the area, for a guest's character the
    /// protagonist. None otherwise.
    fn worn_beside(&self, who: ObjectId) -> Vec<ObjectId> {
        if !self.view.multi_pc {
            return Vec::new();
        }
        let protagonist = self.main_characters().first().copied();
        if protagonist == Some(who) {
            self.view.co_pcs.iter().map(|pc| pc.id).collect()
        } else if self.view.co_pc(who).is_some() {
            protagonist.into_iter().collect()
        } else {
            Vec::new()
        }
    }

    /// Mirror the Protagonist's first non-plot lightsaber and first non-plot Jedi robe
    /// (one basic copy per Guest Co-PC in `PARTY`) when first acquired, in a
    /// multi-PC session.
    fn mirror_pc_gear(&mut self, catalog: &inventory::Catalog, item: ObjectId) {
        if !self.view.multi_pc {
            return;
        }
        let Some(facts) = self
            .state
            .items
            .get(&item.0)
            .filter(|held| !held.plot)
            .and_then(|held| self.state.item_facts(catalog, &held.template))
        else {
            return;
        };
        let saber = !self.state.pc_saber_mirrored && items::is_basic_saber(facts);
        let robe = !self.state.pc_robe_mirrored && items::is_basic_robe(facts);
        if saber || robe {
            self.state.pc_saber_mirrored |= saber;
            self.state.pc_robe_mirrored |= robe;
            self.out.changes.push(Change::MirrorPcGear { saber, robe });
        }
    }

    /// Whether item `item` is a player's character's: the party's (its
    /// shared inventory) or worn by one.
    fn pc_holds(&self, item: ObjectId) -> bool {
        self.state.items.get(&item.0).is_some_and(|held| {
            held.holder == inventory::PARTY || self.is_pc(ObjectId(held.holder))
        })
    }

    /// Item `item`, given a player's character, told in the status
    /// summary by its template.
    fn received(&mut self, item: ObjectId) {
        if let Some(held) = self.state.items.get(&item.0) {
            let template = held.template.clone();
            self.out.statuses.push(StatusKind::Received(template));
        }
    }

    /// The party as scripts index it: the leader first (KOTOR's index 0),
    /// then the PCs by seat and the companions in joining order (the one
    /// the first seat is switched to once, as its PC).
    pub(super) fn party(&self) -> Vec<ObjectId> {
        let mut party = self.main_characters();
        for id in self.state.party.creatures().map(ObjectId) {
            if !party.contains(&id) {
                party.push(id);
            }
        }
        if let Some(leader) = self.leading() {
            party.retain(|id| *id != leader);
            party.insert(0, leader);
        }
        party
    }

    /// `SwitchPlayerCharacter`: the first seat plays companion `npc` in
    /// place of its own character from now (`world::switch`), on its
    /// creature here, else on one made from its template beside the PC (as
    /// the party selection screen makes those it calls); `NPC_PLAYER` (−1)
    /// switches back. In TSL the party is sent to base (`party_to_base`).
    /// False for a companion not available (or a template the module's
    /// plan lacks). The conversations
    /// held with the PC before go on with the PC after (the Leviathan's
    /// switches run in its conversations' scripts).
    fn switch_player(&mut self, npc: i32) -> Value {
        let before = self.view.first_main_character(&self.state.party);
        let switched = self.switched_to(npc);
        let after = self.view.first_main_character(&self.state.party);
        if after != before {
            self.state.talk.retarget(before, after);
        }
        truth(switched)
    }

    /// `switch_player`'s change to the party table: whether it made one.
    fn switched_to(&mut self, npc: i32) -> bool {
        // The character switched to leads (the first seat plays it), until
        // a portrait click or `SetPartyLeader` lends the lead again.
        if npc == NPC_PLAYER {
            let was_switched = self.state.party.switched.is_some();
            self.leave_switched();
            self.state.party.switched = None;
            self.state.party.leader = None;
            if was_switched {
                self.party_to_base();
                self.state.take_back_xp();
            }
            return true;
        }
        let Some(npc) = u8::try_from(npc)
            .ok()
            .filter(|npc| self.state.party.available.contains_key(npc))
        else {
            return false;
        };
        // The body is chosen before the party is sent to base, as the
        // executable chooses it: the creature here, unless TSL is about to
        // send it away as a member (then made anew, Q-0470), else one made
        // beside the PC. A body that cannot be made changes nothing.
        let sends = self.view.module.game == TSL && self.state.party.switched != Some(npc);
        let object = (self.state.party.available.get(&npc))
            .and_then(|slot| slot.object)
            .filter(|_| !(sends && self.state.party.has(npc)));
        let here = object.map(ObjectId).filter(|id| {
            self.exists(*id)
                && self
                    .view
                    .thing(*id)
                    .is_none_or(|thing| thing.character.is_some())
        });
        let place = match here {
            Some(_) => None,
            None if !self.out.ids.any_left() => return false,
            None => match self.npc_place(npc) {
                Some(place) => Some(place),
                None => return false,
            },
        };
        if sends {
            self.party_to_base();
        }
        let made = place.and_then(|(at, yaw)| {
            // As the table keeps it (its sheet, items and career), as the
            // party selection screen makes it.
            super::make_npc(self.library, self.view, self.state, self.out, npc, at, yaw)
        });
        let Some(body) = here.or(made) else {
            return false;
        };
        let changing = self.state.party.switched != Some(npc);
        if changing {
            self.leave_switched();
        }
        if self.state.party.switched.is_none() {
            self.state.put_aside_xp();
        }
        if changing {
            self.state.apply_switched_xp(npc);
        }
        let party = &mut self.state.party;
        if let Some(slot) = party.available.get_mut(&npc) {
            slot.object = Some(body.0);
        }
        party.switched = Some(npc);
        party.leader = None;
        true
    }

    /// Where companion `npc` is made when switched to, beside the PC (a
    /// character's place is its body's origin), if it can be made: its
    /// template in the module's plan, else the one the table kept.
    fn npc_place(&self, npc: u8) -> Option<([f32; 3], f32)> {
        let slot = self.state.party.available.get(&npc)?;
        if self.library.creature(&slot.template).is_none() && slot.template_data.is_none() {
            return None;
        }
        let pc = self.view.first_main_character(&self.state.party);
        let (at, yaw) = match self.view.thing(pc) {
            Some(thing) => (thing.feet(), thing.yaw),
            None => {
                let made = self.out.made.iter().find(|made| made.id == pc)?;
                (made.at, made.yaw)
            }
        };
        let side = self.book.scripts.moves.beside_m;
        Some((super::beside(at, yaw, side), yaw))
    }

    /// The companion played till now is left: as the exe's
    /// `SwitchPlayerCharacter` (`SaveMember`, `KillNPCObject`), the table keeps
    /// it as it stands and its creature goes, so a scene that makes its own
    /// (`a_create_cut`'s Mira, TSL's arena) has the only one of that tag. One
    /// in the party stays here; TSL's switch then sends the party to base
    /// (`party_to_base`).
    fn leave_switched(&mut self) {
        let Some(npc) = self.state.party.switched else {
            return;
        };
        if self.state.party.has(npc) {
            return;
        }
        super::keep_npc(self.view, self.state, self.out, npc);
        let slot = self.state.party.available.get_mut(&npc);
        if let Some(who) = slot.and_then(|slot| slot.object.take()).map(ObjectId) {
            self.carried_to_party(who);
            self.out.deleted.push(who);
            self.out.changes.push(Change::destroy(who));
        }
    }

    /// What `who` carried, its creature going, stays the party's (T3-M4's
    /// shield, from TSL's prologue, as it joins later): the table keeps
    /// what it wears.
    fn carried_to_party(&mut self, who: ObjectId) {
        let carried: Vec<u32> = (self.state.items.held_by(who.0))
            .filter(|(_, held)| held.slot.is_none())
            .map(|(item, _)| item)
            .collect();
        for item in carried {
            self.state
                .carry(self.out, ObjectId(item), crate::inventory::PARTY);
        }
    }

    /// TSL's influence (`Party::influence`), as its exe's commands keep
    /// it: read as it stands (-1 unset); set, or moved from what it is
    /// (`START_INFLUENCE` where unset), within 0 to `MAX_INFLUENCE`; the
    /// table's `INFLUENCE_SLOTS` only. A change is told in the status
    /// summary, gained or lost (a set by which way it went, a move by its
    /// sign), and the companion's creature here follows it
    /// (`influence::moved`).
    fn influence_call(&mut self, bound: Bound, args: &[Value]) -> Value {
        use super::party::INFLUENCE_SLOTS;
        use Bound::*;
        let Some(npc) = u8::try_from(int(args, 0))
            .ok()
            .filter(|npc| *npc < INFLUENCE_SLOTS)
        else {
            return Value::Int(0);
        };
        let influence = &self.book.progression.influence;
        let party = &mut self.state.party;
        let mut now = party.influence(npc);
        let by = int(args, 1);
        let to = match bound {
            SetInfluence => by,
            ModifyInfluence => {
                if now < 0 {
                    now = i32::from(influence.start);
                    party.influence.insert(npc, influence.start);
                }
                now + by
            }
            _ => return Value::Int(now),
        }
        .clamp(0, i32::from(influence.most));
        party.influence.insert(npc, to as u8);
        if to != now {
            let gained = match bound {
                SetInfluence => now < to,
                _ => by > 0,
            };
            super::influence::moved(self.library, self.view, self.state, self.out, npc, gained);
        }
        Value::Int(0)
    }

    /// TSL's `AdjustAlignment` on `who`, `shift` toward side `toward` (to
    /// neutral no further than `sheet::NEUTRAL`), as its executable's command and
    /// `CSWSCreatureStats::ModifyAlignment` do it. A player's own
    /// character moves, and unless `quiet` the `G_PC_Light_Total` or
    /// `G_PC_Dark_Total` global counts the points (to 127) and
    /// `G_PC_Align_Val` takes its new alignment, which every companion
    /// here then follows (`influence::follow`). A companion in the party
    /// moves its base alignment and follows from it; anyone else simply
    /// moves. Unless `quiet`, a shift on one in the party is told in the
    /// status summary, light or dark, though the end of the scale held it.
    fn adjust_alignment(&mut self, who: ObjectId, (toward, shift): (i32, i32), quiet: bool) {
        use super::influence;
        use alignment::{DARK_SIDE, LIGHT_SIDE, NEUTRAL};
        const LIGHT_TOTAL: &str = "G_PC_Light_Total";
        const DARK_TOTAL: &str = "G_PC_Dark_Total";
        let Some(sheet) = influence::sheet(self.view, self.out, who) else {
            return;
        };
        let was = i32::from(sheet.good_evil);
        let neutral = i32::from(crate::combat::sheet::NEUTRAL);
        let delta = match toward {
            LIGHT_SIDE => shift,
            DARK_SIDE => -shift,
            NEUTRAL if was > neutral => -(was - neutral).min(shift),
            NEUTRAL => (neutral - was).min(shift),
            _ => 0,
        };
        // The executable carries the shift as a 16-bit number.
        let delta = i32::from(delta as i16);
        let made = self.view.party.contains(&who);
        if made && !quiet {
            let counted = match toward {
                LIGHT_SIDE => Some((LIGHT_TOTAL, shift)),
                DARK_SIDE => Some((DARK_TOTAL, shift)),
                NEUTRAL if delta > 0 => Some((LIGHT_TOTAL, delta)),
                NEUTRAL if delta < 0 => Some((DARK_TOTAL, -delta)),
                _ => None,
            };
            if let Some((total, by)) = counted
                && declared(self.view.module, total, Global::Number)
            {
                let now = global(&self.state.numbers, total).copied().unwrap_or(0);
                if now != i32::from(i8::MAX) {
                    let to = (now + by).min(i32::from(i8::MAX));
                    let to = i32::from(to as i8);
                    influence::set_number(self.view, self.state, self.out, total, to);
                }
            }
        }
        let member = self
            .state
            .party
            .available
            .iter()
            .find(|(npc, slot)| slot.object == Some(who.0) && self.state.party.has(**npc))
            .map(|(npc, _)| *npc);
        let moved = |from: i32| (from + delta).clamp(0, 100) as u8;
        if made {
            let to = moved(was);
            influence::set_alignment(self.view, self.out, who, to);
            if self.mirrors_to_guests(who) {
                self.out
                    .changes
                    .push(Change::MirrorAlignment { good_evil: to });
            }
            if !quiet {
                influence::lead(self.library, self.view, self.state, self.out, to);
            }
        } else if let Some(npc) = member {
            if let Some(base) = influence::base(self.view, self.out, self.state, npc, who) {
                self.state.party.bases.insert(npc, moved(i32::from(base)));
            }
            self.follow_influence(who);
        } else {
            influence::set_alignment(self.view, self.out, who, moved(was));
        }
        if !quiet && delta != 0 && (made || member.is_some()) {
            let light = delta > 0;
            self.out.statuses.push(StatusKind::Alignment { light });
        }
    }

    /// Companion `npc` out of the party (`RemovePartyMember`), the table
    /// keeping it as it stands, the puppet with it leaving too; its
    /// creature, if it was in. In TSL its effects end, as the executable's
    /// `RemoveMember` ends them.
    fn remove_member(&mut self, npc: u8) -> Option<ObjectId> {
        super::keep_npc(self.view, self.state, self.out, npc);
        let left = self.state.party.leave(npc).map(ObjectId)?;
        self.out.changes.push(Change::Leave { who: left });
        super::puppet_leaves(self.view, self.state, self.out, npc, self.book);
        if self.view.module.game == TSL {
            let after = self.state.applied.len() as u32;
            self.state.removed.push((left.0, None, after));
        }
        Some(left)
    }

    /// TSL's companion `npc` sent to base (`RemoveNPCFromPartyToBase`):
    /// out of the party, the table keeping it as it stood, and its creature
    /// sent away (faded out). Whether a creature was sent away.
    fn send_to_base(&mut self, npc: u8) -> bool {
        self.remove_member(npc);
        let here = (self.state.party.available.get(&npc))
            .and_then(|slot| slot.object)
            .map(ObjectId)
            .and_then(|who| Some((who, self.view.thing(who)?.kind)));
        let sent = here.filter(|_| !self.state.party.has(npc));
        if let Some((who, kind)) = sent {
            if let Some(slot) = self.state.party.available.get_mut(&npc) {
                slot.object = None;
            }
            self.carried_to_party(who);
            // Deleted at once (`KillNPCObject`): the area's enter script
            // that sends the party to base then finds the companion gone
            // and makes it anew (403DXN's `k_403_enter` on the return for
            // the strike on the tomb: `SpawnAvailableNPC` where
            // `GetObjectByTag` finds none).
            self.out.deleted.push(who);
            self.out
                .changes
                .push(Change::fade_away_with_rules(who, kind, self.book));
        }
        sent.is_some()
    }

    /// TSL's switch of the character the first seat plays sends the whole
    /// party to base, the last to join first, as its executable's
    /// `SwitchPlayerCharacter` ends (`RemoveMember`, then `KillNPCObject`,
    /// for each member). Goto's yacht relies on it: the companions who came
    /// aboard with the Exile leave, and the second of the two the player
    /// sent joins the first at the docking bay.
    fn party_to_base(&mut self) {
        if self.view.module.game != TSL {
            return;
        }
        let members = self.state.party.members.clone();
        for npc in members.into_iter().rev() {
            self.send_to_base(npc);
        }
    }

    /// TSL's companion `who` takes the alignment its influence gives it
    /// (`influence::follow`).
    fn follow_influence(&mut self, who: ObjectId) {
        super::influence::follow(self.library, self.view, self.state, self.out, who);
    }

    /// TSL's puppets (`Party::puppets`, `PUP_*` 0 to 2), as its executable's
    /// party table keeps them: made available once, by template or by a
    /// creature (moved into the puppets' faction; the slot's creature stays
    /// unset); given to a companion whose creature is here; made (its
    /// creature here moved instead); taken into the party (two at most,
    /// each once, following and fighting as a companion does); its owner
    /// asked after (a companion in the party). An owner joining or leaving
    /// brings it or sends it away (`script::puppet_joins`).
    fn puppet_call(&mut self, bound: Bound, caller: ObjectId, args: &[Value]) -> Value {
        use Bound::*;
        /// `STANDARD_FACTION_PARTYPUPPET`.
        const PUPPETS_FACTION: u8 = 23;
        let pup = u8::try_from(int(args, 0))
            .ok()
            .filter(|pup| *pup < party::PUPPETS);
        let available = pup.filter(|pup| self.state.party.puppets.contains_key(pup));
        match bound {
            AddAvailablePUPByTemplate | AddAvailablePUPByObject => {
                let template = match bound {
                    AddAvailablePUPByTemplate => Some(resref(text(args, 1))),
                    _ => {
                        let who = object(args, 1);
                        let template = self.instance(who).map(|data| data.template.clone());
                        if template.is_some()
                            && self.character(who).is_some()
                            && available.is_none()
                        {
                            let faction = PUPPETS_FACTION;
                            self.out.set_faction(who, faction);
                        }
                        template
                    }
                };
                let added =
                    pup.filter(|_| available.is_none())
                        .zip(template)
                        .map(|(pup, template)| {
                            let puppet = super::party::Puppet {
                                template,
                                object: None,
                                owner: None,
                                joined: false,
                            };
                            self.state.party.puppets.insert(pup, puppet);
                        });
                truth(added.is_some())
            }
            AssignPUP => {
                let npc = u8::try_from(int(args, 1))
                    .ok()
                    .filter(|npc| *npc < party::INFLUENCE_SLOTS);
                let party = &self.state.party;
                let owner_here = npc
                    .and_then(|npc| party.available.get(&npc)?.object)
                    .is_some_and(|id| self.exists(ObjectId(id)));
                match (available, npc) {
                    (Some(pup), Some(npc)) if owner_here => {
                        if let Some(puppet) = self.state.party.puppets.get_mut(&pup) {
                            puppet.owner = Some(npc);
                        }
                        truth(true)
                    }
                    _ => truth(false),
                }
            }
            SpawnAvailablePUP => {
                let Some(puppet) =
                    available.and_then(|pup| self.state.party.puppets.get(&pup).cloned())
                else {
                    return Value::Object(ObjectId::INVALID);
                };
                let here = puppet
                    .object
                    .map(ObjectId)
                    .filter(|who| self.view.thing(*who).is_some());
                let made = self.place(args, 1).and_then(|(at, yaw)| match here {
                    Some(who) => {
                        self.out.changes.push(Change::Jump {
                            who,
                            to: at,
                            yaw,
                            queued: false,
                        });
                        Some(who)
                    }
                    None => self.make(&puppet.template, at, yaw),
                });
                if let (Some(pup), Some(made)) = (available, made)
                    && let Some(puppet) = self.state.party.puppets.get_mut(&pup)
                {
                    puppet.object = Some(made.0);
                }
                Value::Object(made.unwrap_or(ObjectId::INVALID))
            }
            AddPartyPuppet => {
                let who = object(args, 1);
                let party = &self.state.party;
                let room =
                    party.puppet_creatures().count() < self.book.progression.party.puppets_joined;
                let another = party
                    .puppets
                    .iter()
                    .any(|(of, puppet)| Some(*of) != available && puppet.object == Some(who.0));
                let fits = room && !another && self.exists(who);
                match available.and_then(|pup| self.state.party.puppets.get_mut(&pup)) {
                    Some(puppet) if fits && !puppet.joined => {
                        puppet.object = Some(who.0);
                        puppet.joined = true;
                        self.out.changes.push(Change::Join { who });
                        truth(true)
                    }
                    _ => truth(false),
                }
            }
            // The table keeps no puppet but its template: nothing more to
            // keep, the slot's creature unchanged (no TSL script calls it).
            SavePUPByObject => Value::Int(0),
            GetIsPuppet => truth(
                self.state
                    .party
                    .puppet_of(object(args, 0).0, true)
                    .is_some(),
            ),
            // The companion in the party it was given to, by its creature.
            GetPUPOwner => maybe(
                self.state
                    .party
                    .puppet_owner(object(args, 0).0)
                    .map(ObjectId),
            ),
            // A puppet in the party follows its owner until its queue is
            // cleared (`Action::FollowOwner`); anyone else queues nothing.
            // The executable takes the range as given; ours keeps it to
            // `FOLLOW_LEAST`, since a run onto the owner's own spot never
            // arrives here (the walker stops at its body) and would requeue
            // every step.
            ActionFollowOwner => match self.state.party.puppet_of(caller.0, true) {
                Some(_) => self.queue(
                    caller,
                    Action::FollowOwner {
                        range: float(args, 0).fmax(self.book.scripts.moves.follow_least),
                    },
                ),
                None => Value::Int(0),
            },
            _ => Value::Int(0),
        }
    }

    /// The party table's routines (`script::party`). `NPC_PLAYER` (−1) and
    /// other numbers out of range name no companion.
    fn party_call(&mut self, bound: Bound, args: &[Value]) -> Value {
        use Bound::*;
        let npc = u8::try_from(int(args, 0)).ok();
        let party = &mut self.state.party;
        match bound {
            AddAvailableNPCByObject | AddAvailableNPCByTemplate => {
                let template = match bound {
                    AddAvailableNPCByTemplate => Some(resref(text(args, 1))),
                    _ => self
                        .instance(object(args, 1))
                        .map(|data| data.template.clone()),
                };
                // By object, the executables save the creature into the
                // table and do not make it the companion's creature: the
                // table names no creature until one is spawned for it or
                // it joins the party. A switch to it then makes a new one
                // at the player's place. TSL's Telos destroys the B-4D4 it
                // adds and switches to (`a_b4d4control`), and a scene may
                // jump the creature it adds out of sight first.
                let object = (bound == AddAvailableNPCByObject).then(|| object(args, 1));
                // TSL: the companion takes its influence's alignment, its
                // influence started (by a creature of the template, whose
                // tag names it, when made available by template).
                let facts = template
                    .as_deref()
                    .and_then(|template| self.library.creature(template));
                let tag = facts.map(|facts| facts.tag.to_ascii_lowercase());
                // The creature kept with it (KOTOR's table keeps the
                // creature): a module that lacks its template makes it too.
                let template_data = match object {
                    Some(who) => self.instance(who),
                    None => facts.map(|facts| &**facts),
                }
                .map(|facts| crate::pack::creature_bytes(facts).into());
                let party = &mut self.state.party;
                // A companion already available is refused and its slot
                // kept, as TSL's executable refuses it (reone too). A slot
                // made anew lost the creature in the party: the leader key
                // and the level-up no longer found it, and the party
                // selection screen made a second one (#396).
                let npc = npc.filter(|npc| !party.available.contains_key(npc));
                let added = npc.zip(template).map(|(npc, template)| {
                    party.available.insert(
                        npc,
                        party::Npc {
                            template,
                            object: None,
                            kept: None,
                            template_data,
                        },
                    );
                });
                use super::influence::{KREIA, NPC_TAGS};
                match npc.zip(object).filter(|_| added.is_some()) {
                    Some((npc, who)) => {
                        // Its items, sheet and points as it stands, for the
                        // creature made of it next.
                        super::keep_creature(self.view, self.state, self.out, npc, who);
                        let own_xp = self.state.xp(who.0);
                        self.state.keep_npc_own_xp(npc, own_xp);
                        self.follow_influence(who)
                    }
                    None if added.is_some() && self.library.influences() => {
                        if let Some(tag) = tag.filter(|tag| tag != KREIA)
                            && let Some(npc) = NPC_TAGS.iter().position(|of| *of == tag)
                        {
                            super::influence::start(self.library, self.state, npc as u8, &tag);
                        }
                    }
                    None => {}
                }
                truth(added.is_some())
            }
            RemoveAvailableNPC => {
                // The companion the first seat plays: the player is their
                // own character again, as the scripts' switch back after
                // it makes them (TSL's Telos lets B-4D4 go, then switches
                // back, `a_czerkapad`), and its creature goes.
                if npc.is_some() && party.switched == npc {
                    self.switch_player(NPC_PLAYER);
                }
                let party = &mut self.state.party;
                let gone = npc.and_then(|npc| {
                    let left = party.leave(npc);
                    party.available.remove(&npc).map(|_| left)
                });
                if let Some(npc) = npc {
                    self.state.clear_npc_own_xp(npc);
                }
                if let Some(Some(who)) = gone {
                    self.out.changes.push(Change::Leave { who: ObjectId(who) });
                }
                truth(gone.is_some())
            }
            IsAvailableCreature => truth(npc.is_some_and(|npc| party.available.contains_key(&npc))),
            AddPartyMember => {
                let who = object(args, 1);
                // One made this step (spawned, then asked to join) counts.
                let exists = self.exists(who);
                let party = &mut self.state.party;
                let joined = exists && npc.is_some_and(|npc| party.join(npc, who.0));
                if let (true, Some(npc)) = (joined, npc) {
                    self.state.clear_npc_own_xp(npc);
                    self.state.takes_in(self.library.items(), who.0);
                    self.out.changes.push(Change::Join { who });
                    self.follow_influence(who);
                    super::puppet_joins(self.library, self.view, self.state, self.out, npc, who);
                }
                truth(joined)
            }
            RemovePartyMember => truth(npc.and_then(|npc| self.remove_member(npc)).is_some()),
            // TSL's: out of the party, its creature sent away (faded out),
            // the table keeping it as it stood; whether one was sent away.
            RemoveNPCFromPartyToBase => {
                let Some(npc) = npc.filter(|npc| *npc < party::INFLUENCE_SLOTS) else {
                    return truth(false);
                };
                truth(self.send_to_base(npc))
            }
            // TSL's: each available companion's (and the Remote's) creature
            // in this module found again by its tag.
            RebuildPartyTable => {
                for (npc, tag) in super::influence::NPC_TAGS.iter().enumerate() {
                    let found = self.by_tag(tag, 0, Some(ObjectKind::Creature));
                    if let Some(slot) = self.state.party.available.get_mut(&(npc as u8))
                        && found != ObjectId::INVALID
                    {
                        slot.object = Some(found.0);
                    }
                }
                let remote = self.by_tag(REMOTE, 0, Some(ObjectKind::Creature));
                if let Some(puppet) = self.state.party.puppets.get_mut(&0)
                    && remote != ObjectId::INVALID
                {
                    puppet.object = Some(remote.0);
                }
                Value::Int(0)
            }
            // TSL's: the creature given kept as the companion's, its slot's
            // creature unchanged.
            SaveNPCByObject => {
                if let Some(npc) = npc.filter(|npc| *npc < party::INFLUENCE_SLOTS) {
                    super::keep_creature(self.view, self.state, self.out, npc, object(args, 1));
                }
                Value::Int(0)
            }
            IsNPCPartyMember => truth(npc.is_some_and(|npc| party.has(npc))),
            // The PC switched to is counted once (`party`), a member
            // without a creature here too.
            GetPartyMemberCount => {
                let switched = party.switched.filter(|npc| party.has(*npc));
                let members = party.members.len() - usize::from(switched.is_some());
                let guests = self.guests_reached().len();
                Value::Int((self.view.party.len() + members + guests) as i32)
            }
            SetPartyLeader => {
                party.leader = npc.filter(|npc| party.has(*npc));
                truth(npc.is_none() || party.leader.is_some())
            }
            GetNPCAIStyle => Value::Int(
                party
                    .ai_styles
                    .get(&object(args, 0).0)
                    .copied()
                    .unwrap_or(0),
            ),
            SetNPCAIStyle => {
                party.ai_styles.insert(object(args, 0).0, int(args, 1));
                Value::Int(0)
            }
            GetPartyAIStyle => Value::Int(party.party_ai),
            SetPartyAIStyle => {
                party.party_ai = int(args, 0);
                Value::Int(0)
            }
            GetSoloMode => truth(party.solo),
            SetSoloMode => {
                party.solo = int(args, 0) != 0;
                Value::Int(0)
            }
            GetPlayerRestrictMode => truth(party.restrict),
            SetPlayerRestrictMode => {
                party.restrict = int(args, 0) != 0;
                Value::Int(0)
            }
            // -1 for a companion not in the party table at all (TSL's
            // nwscript.nss), else whether it may be picked: TSL's Ebon Hawk
            // takes 1 or 0 as "available" (k_003ebo_enter, Visas's arrival
            // asking she is not yet) [verify in the exe].
            GetNPCSelectability => Value::Int(match npc {
                Some(npc) if party.available.contains_key(&npc) => {
                    i32::from(!party.unselectable.contains(&npc))
                }
                _ => -1,
            }),
            // TSL's program changes the flag only for a companion the party
            // table has made available, and a call for any other does
            // nothing. The flag is never reset when a companion is made
            // available later.
            SetNPCSelectability => {
                if let Some(npc) = npc.filter(|npc| party.available.contains_key(npc)) {
                    if int(args, 1) != 0 {
                        party.unselectable.remove(&npc);
                    } else {
                        party.unselectable.insert(npc);
                    }
                }
                Value::Int(0)
            }
            _ => Value::Int(0),
        }
    }
}

/// Counts one more call of the routine or run of the script `name` in
/// `counts`. The name is copied only the first time it is counted.
pub(super) fn counted(counts: &mut std::collections::BTreeMap<String, usize>, name: &str) {
    match counts.get_mut(name) {
        Some(count) => *count += 1,
        None => {
            counts.insert(name.to_owned(), 1);
        }
    }
}

impl Host for Engine<'_> {
    fn counts(&self) -> bool {
        !self.guests_reached().is_empty()
    }

    fn counted(&mut self, routine: &Routine, counter: vm::Counter, value: &mut i32) {
        let bound = self.library.bound.get(usize::from(routine.id));
        if bound.copied().flatten() == Some(Bound::GetPartyMemberByIndex) {
            self.walk_party(counter, value);
        }
    }

    fn action(
        &mut self,
        routine: &Routine,
        caller: ObjectId,
        mut args: Vec<Value>,
    ) -> Result<Value, String> {
        let mut gap = false;
        // A script of the game or of a mod names install rows of
        // `spells.2da` and `feat.2da`, which the sim's canonical numbers
        // stand for (`super::rows`).
        let install = self.library.speaks_install(self.script);
        if install {
            super::rows::args_in(self.library, &routine.name, &mut args);
        }
        // Where the executables stop the script (`minigame::aborts`).
        if super::minigame::aborts(&routine.name) {
            counted(&mut self.report.calls, &routine.name);
            return Err(super::minigame::ABORTED.into());
        }
        let bound = self
            .library
            .bound
            .get(usize::from(routine.id))
            .copied()
            .flatten();
        // The minigames' routines go to their own module first.
        let minigame = routine
            .name
            .starts_with("SWMG_")
            .then(|| super::minigame::call(self, routine, caller, &args))
            .flatten();
        let value = match bound {
            _ if let Some(value) = minigame => {
                counted(&mut self.report.calls, &routine.name);
                value
            }
            Some(bound) => {
                counted(&mut self.report.calls, &routine.name);
                self.call(bound, caller, &args)
            }
            // An effect the sim does not carry out yet is still a value
            // (`script::effects`), counted where it is applied.
            None if routine.ret == script_ncs::Type::Effect => {
                counted(&mut self.report.calls, &routine.name);
                super::unbound::warn(
                    &routine.name,
                    self.script,
                    "Its effect does nothing when it is applied.",
                );
                self.effect_value(Effect::Other(routine.name.clone()))
            }
            None => {
                counted(&mut self.report.gaps, &routine.name);
                super::unbound::warn(
                    &routine.name,
                    self.script,
                    "The call does nothing and returns an empty value.",
                );
                gap = true;
                // A gap called as an action still takes its place in the
                // queue (`GetCurrentAction`, what follows waits on it).
                if routine.name.starts_with("Action") {
                    self.queue(
                        caller,
                        Action::Instant {
                            routine: routine.name.clone(),
                        },
                    );
                }
                Value::empty(routine.ret)
            }
        };
        let value = match install {
            true => super::rows::value_out(self.library, &routine.name, talent(&args, 0), value),
            false => value,
        };
        let shown = match &value {
            Value::Int(_) if routine.ret == script_ncs::Type::Void => None,
            Value::Int(_) | Value::Float(_) | Value::Object(_) | Value::String(_) => Some(&value),
            _ => None,
        };
        self.report
            .trace
            .call(self.view.now_ms, &routine.name, &args, gap, shown);
        Ok(value)
    }
}

/// Local number `index` of `game` holding `value`, as the games' var tables
/// keep one: a byte, read back unsigned (-1 reads 255; a save from before
/// keeps a wider number, read as its byte too); `None` past the last slot
/// (K1 keeps `rules::scripts::locals::K1_NUMBERS`, TSL `TSL_NUMBERS`), where
/// nothing is kept and 0 is read.
pub(crate) fn local_number_with_rules(
    game: &str,
    index: i32,
    value: i32,
    book: &rules::RuleBook,
) -> Option<i32> {
    let slots = if game == TSL {
        book.scripts.locals.tsl_numbers
    } else {
        book.scripts.locals.k1_numbers
    };
    (0..slots).contains(&index).then_some(value & 0xff)
}

pub(crate) fn local_boolean_with_rules(game: &str, index: i32, book: &rules::RuleBook) -> bool {
    let slots = if game == TSL {
        book.scripts.locals.tsl_booleans
    } else {
        book.scripts.locals.k1_booleans
    };
    (0..slots).contains(&index)
}

/// What `GetLocalBoolean` reads of local boolean `index`, `set` or not:
/// both executables' `CSWVarTable::GetLocalBoolean` mask the bit in its
/// word (`1 << index` masked, the shift's count taken modulo 32 as x86's
/// `shl` takes it) and `ExecuteCommandGetLocalValue` pushes that as it is,
/// not 1: true reads 1 only for indices 0, 32, 64 and so on, and a script's
/// `== TRUE` on another is false, as in the games.
pub(crate) fn local_boolean_read(index: i32, set: bool) -> i32 {
    if set {
        1i32.wrapping_shl(index as u32)
    } else {
        0
    }
}

/// What a script's `GetLocalNumber` (`boolean`: `GetLocalBoolean`) on
/// object `id` reads of its local `index` now, in a module of a game
/// (`place`: the game, the module): a number as its byte, unsigned
/// (`local_number`); a boolean as its bit in its word (`local_boolean_read`).
#[cfg_attr(not(feature = "probes"), allow(dead_code))]
pub fn local(state: &State, place: (&str, &str), id: ObjectId, boolean: bool, index: i32) -> i32 {
    local_with_rules(state, place, id, boolean, index, &rules::DEFAULTS)
}

/// [`local`] reading a live [`rules::RuleBook`].
pub fn local_with_rules(
    state: &State,
    place: (&str, &str),
    id: ObjectId,
    boolean: bool,
    index: i32,
    book: &rules::RuleBook,
) -> i32 {
    let (game, module) = place;
    let owner = local_owner(module, id);
    let legacy = (id == MODULE || id == AREA).then(|| legacy_local_owner_hash(module, id));
    local_for_owner_with_rules(state, game, owner, legacy, boolean, index, book)
}

fn local_for_owner_with_rules(
    state: &State,
    game: &str,
    owner: crate::LocalOwnerKey,
    legacy_hash: Option<u32>,
    boolean: bool,
    index: i32,
    book: &rules::RuleBook,
) -> i32 {
    let kind = u8::from(!boolean);
    let kept = state
        .locals
        .get(&(owner, kind, index))
        .copied()
        .or_else(|| {
            legacy_hash.and_then(|hash| {
                state
                    .locals
                    .get(&(crate::LocalOwnerKey::LegacyHash(hash), kind, index))
                    .copied()
            })
        })
        .unwrap_or(0);
    if boolean {
        local_boolean_read(
            index,
            local_boolean_with_rules(game, index, book) && kept != 0,
        )
    } else {
        local_number_with_rules(game, index, kept, book).unwrap_or(0)
    }
}

/// Legacy pre-M4 23-bit FNV hash for `MODULE`/`AREA` locals, kept only for
/// reading migrated pre-M4 saves (`B6`).
pub fn legacy_local_owner_hash(module: &str, id: ObjectId) -> u32 {
    let hash = key(module).bytes().fold(0x811c_9dc5u32, |hash, byte| {
        (hash ^ u32::from(byte)).wrapping_mul(0x0100_0193)
    });
    0x7c00_0000 | (hash & 0x00ff_fffe) | u32::from(id == AREA)
}

/// Collision-free owner key for `id`'s locals (`PR 4.0b` / `B6`):
/// - `MODULE` -> `LocalOwnerKey::Module(lowercase_module)`
/// - `AREA` -> `LocalOwnerKey::Area(lowercase_module)`
/// - per-cell Area IDs in `0x7b00_0000..=0x7bff_ffff` -> `LocalOwnerKey::CellArea(cell)`
/// - any entity or item (`FIRST_ITEM + n`) -> `LocalOwnerKey::Entity(id.0)` (zero collision!).
pub fn local_owner(module: &str, id: ObjectId) -> crate::LocalOwnerKey {
    if id == MODULE {
        crate::LocalOwnerKey::Module(key(module))
    } else if id == AREA {
        crate::LocalOwnerKey::Area(key(module))
    } else if let Some(cell) = sim_core::id_space::cell_of_area_object_id(id.0) {
        crate::LocalOwnerKey::CellArea(cell)
    } else {
        crate::LocalOwnerKey::Entity(id.0)
    }
}

/// The minigame run code `caller` defers or assigns runs for (`Event::run`).
fn deferring_run(event: &Event, caller: ObjectId) -> Option<u8> {
    super::minigame::acting_run(event, caller).and_then(|run| u8::try_from(run).ok())
}

/// Whether `id` is a character in the party (a player or a companion).
/// Whether `slot` holds a weapon in a hand (`inventory::slots`).
fn in_hand(slot: u8) -> bool {
    use crate::inventory::slots;
    matches!(slot, slots::RIGHT_WEAPON | slots::LEFT_WEAPON)
}

fn view_in_party(view: &View, id: ObjectId) -> bool {
    (view.thing(id).and_then(|thing| thing.character.as_ref())).is_some_and(|c| c.party)
}
