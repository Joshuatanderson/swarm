use rand::Rng;
use rodio::{Decoder, OutputStream, OutputStreamHandle, Sink};
use std::io::Cursor;

// ── Gender ─────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Gender {
    Male,
    Female,
}

// ── Sound categories ────────────────────────────────────────────────────────

#[derive(Debug, Clone, Copy)]
#[allow(dead_code)]
pub enum SoundCategory {
    Death,
    Acknowledge,
    Action,
    Alarm,
    Ui,
    BuildingSelect,
}

impl SoundCategory {
    pub fn sounds(self) -> &'static [&'static [u8]] {
        match self {
            SoundCategory::Death => &FEMALE_DEATH_SOUNDS,
            SoundCategory::Acknowledge => &FEMALE_ACKNOWLEDGE_SOUNDS,
            SoundCategory::Action => &FEMALE_ACTION_SOUNDS,
            SoundCategory::Alarm => &ALARM_SOUNDS,
            SoundCategory::Ui => &UI_SOUNDS,
            SoundCategory::BuildingSelect => &BUILDING_SELECT_SOUNDS,
        }
    }

    pub fn gendered_sounds(self, gender: Gender) -> &'static [&'static [u8]] {
        match (self, gender) {
            (SoundCategory::Death, Gender::Male) => &MALE_DEATH_SOUNDS,
            (SoundCategory::Death, Gender::Female) => &FEMALE_DEATH_SOUNDS,
            (SoundCategory::Acknowledge, Gender::Male) => &MALE_ACKNOWLEDGE_SOUNDS,
            (SoundCategory::Acknowledge, Gender::Female) => &FEMALE_ACKNOWLEDGE_SOUNDS,
            (SoundCategory::Action, Gender::Male) => &MALE_ACTION_SOUNDS,
            (SoundCategory::Action, Gender::Female) => &FEMALE_ACTION_SOUNDS,
            // Alarm, Ui, and BuildingSelect are ungendered.
            (SoundCategory::Alarm, _) => &ALARM_SOUNDS,
            (SoundCategory::Ui, _) => &UI_SOUNDS,
            (SoundCategory::BuildingSelect, _) => &BUILDING_SELECT_SOUNDS,
        }
    }
}

// ── Embedded sound data ─────────────────────────────────────────────────────

static FEMALE_DEATH_SOUNDS: [&[u8]; 12] = [
    include_bytes!("../assets/sounds/death/female_death_01.ogg"),
    include_bytes!("../assets/sounds/death/female_death_02.ogg"),
    include_bytes!("../assets/sounds/death/female_death_03.ogg"),
    include_bytes!("../assets/sounds/death/female_death_04.ogg"),
    include_bytes!("../assets/sounds/death/female_death_05.ogg"),
    include_bytes!("../assets/sounds/death/female_death_06.ogg"),
    include_bytes!("../assets/sounds/death/female_death_07.ogg"),
    include_bytes!("../assets/sounds/death/female_death_08.ogg"),
    include_bytes!("../assets/sounds/death/female_death_09.ogg"),
    include_bytes!("../assets/sounds/death/female_death_10.ogg"),
    include_bytes!("../assets/sounds/death/female_death_11.ogg"),
    include_bytes!("../assets/sounds/death/female_death_12.ogg"),
];

static MALE_DEATH_SOUNDS: [&[u8]; 12] = [
    include_bytes!("../assets/sounds/death/male_death_01.ogg"),
    include_bytes!("../assets/sounds/death/male_death_02.ogg"),
    include_bytes!("../assets/sounds/death/male_death_03.ogg"),
    include_bytes!("../assets/sounds/death/male_death_04.ogg"),
    include_bytes!("../assets/sounds/death/male_death_05.ogg"),
    include_bytes!("../assets/sounds/death/male_death_06.ogg"),
    include_bytes!("../assets/sounds/death/male_death_07.ogg"),
    include_bytes!("../assets/sounds/death/male_death_08.ogg"),
    include_bytes!("../assets/sounds/death/male_death_09.ogg"),
    include_bytes!("../assets/sounds/death/male_death_10.ogg"),
    include_bytes!("../assets/sounds/death/male_death_11.ogg"),
    include_bytes!("../assets/sounds/death/male_death_12.ogg"),
];

static FEMALE_ACKNOWLEDGE_SOUNDS: [&[u8]; 2] = [
    include_bytes!("../assets/sounds/voice_acknowledge/female_my_lord_1.ogg"),
    include_bytes!("../assets/sounds/voice_acknowledge/female_what_is_it_1.ogg"),
];

static MALE_ACKNOWLEDGE_SOUNDS: [&[u8]; 2] = [
    include_bytes!("../assets/sounds/voice_acknowledge/male_my_lord_1.ogg"),
    include_bytes!("../assets/sounds/voice_acknowledge/male_what_is_it_1.ogg"),
];

static FEMALE_ACTION_SOUNDS: [&[u8]; 13] = [
    include_bytes!("../assets/sounds/voice_action/female_attack_1.ogg"),
    include_bytes!("../assets/sounds/voice_action/female_build_1.ogg"),
    include_bytes!("../assets/sounds/voice_action/female_fish_1.ogg"),
    include_bytes!("../assets/sounds/voice_action/female_garrison_1.ogg"),
    include_bytes!("../assets/sounds/voice_action/female_gather_together_1.ogg"),
    include_bytes!("../assets/sounds/voice_action/female_go_out_against_1.ogg"),
    include_bytes!("../assets/sounds/voice_action/female_heal_1.ogg"),
    include_bytes!("../assets/sounds/voice_action/female_hello_1.ogg"),
    include_bytes!("../assets/sounds/voice_action/female_herd_1.ogg"),
    include_bytes!("../assets/sounds/voice_action/female_hunt_1.ogg"),
    include_bytes!("../assets/sounds/voice_action/female_repair_1.ogg"),
    include_bytes!("../assets/sounds/voice_action/female_walk_1.ogg"),
    include_bytes!("../assets/sounds/voice_action/female_work_land_1.ogg"),
];

static MALE_ACTION_SOUNDS: [&[u8]; 16] = [
    include_bytes!("../assets/sounds/voice_action/male_attack_1.ogg"),
    include_bytes!("../assets/sounds/voice_action/male_build_1.ogg"),
    include_bytes!("../assets/sounds/voice_action/male_fight_1.ogg"),
    include_bytes!("../assets/sounds/voice_action/male_fish_1.ogg"),
    include_bytes!("../assets/sounds/voice_action/male_garrison_1.ogg"),
    include_bytes!("../assets/sounds/voice_action/male_gather_together_1.ogg"),
    include_bytes!("../assets/sounds/voice_action/male_go_out_against_1.ogg"),
    include_bytes!("../assets/sounds/voice_action/male_heal_1.ogg"),
    include_bytes!("../assets/sounds/voice_action/male_hello_1.ogg"),
    include_bytes!("../assets/sounds/voice_action/male_herd_1.ogg"),
    include_bytes!("../assets/sounds/voice_action/male_hunt_1.ogg"),
    include_bytes!("../assets/sounds/voice_action/male_march_1.ogg"),
    include_bytes!("../assets/sounds/voice_action/male_repair_1.ogg"),
    include_bytes!("../assets/sounds/voice_action/male_retreat_1.ogg"),
    include_bytes!("../assets/sounds/voice_action/male_walk_1.ogg"),
    include_bytes!("../assets/sounds/voice_action/male_work_land_1.ogg"),
];

static ALARM_SOUNDS: [&[u8]; 15] = [
    include_bytes!("../assets/sounds/alarm/alarmalert0.ogg"),
    include_bytes!("../assets/sounds/alarm/alarmalert1.ogg"),
    include_bytes!("../assets/sounds/alarm/alarmalert2.ogg"),
    include_bytes!("../assets/sounds/alarm/alarmattackcity_1.ogg"),
    include_bytes!("../assets/sounds/alarm/alarmattackplayer_1.ogg"),
    include_bytes!("../assets/sounds/alarm/alarmattackunit_1.ogg"),
    include_bytes!("../assets/sounds/alarm/alarmcreatefemale.ogg"),
    include_bytes!("../assets/sounds/alarm/alarmcreateworker_1.ogg"),
    include_bytes!("../assets/sounds/alarm/alarmdefeat_1.ogg"),
    include_bytes!("../assets/sounds/alarm/alarmherodead_1.ogg"),
    include_bytes!("../assets/sounds/alarm/alarmherojoin_1.ogg"),
    include_bytes!("../assets/sounds/alarm/alarmnoresource_1.ogg"),
    include_bytes!("../assets/sounds/alarm/alarmresearchphase_1.ogg"),
    include_bytes!("../assets/sounds/alarm/alarmresearchtech_1.ogg"),
    include_bytes!("../assets/sounds/alarm/alarmvictory_1.ogg"),
];

static UI_SOUNDS: [&[u8]; 2] = [
    include_bytes!("../assets/sounds/ui/chat_alert.ogg"),
    include_bytes!("../assets/sounds/ui/gamesetup_join.ogg"),
];

static BUILDING_SELECT_SOUNDS: [&[u8]; 1] = [
    include_bytes!("../assets/sounds/building/sel_civ_center.ogg"),
];

// ── AudioEngine ─────────────────────────────────────────────────────────────

/// Lazy audio engine: defers CoreAudio initialization until the first sound
/// plays, so window creation is not blocked.
pub struct AudioEngine {
    inner: Option<AudioInner>,
    init_attempted: bool,
}

struct AudioInner {
    _stream: OutputStream,
    stream_handle: OutputStreamHandle,
}

impl AudioEngine {
    pub fn new() -> Self {
        Self {
            inner: None,
            init_attempted: false,
        }
    }

    fn ensure_init(&mut self) {
        if self.init_attempted {
            return;
        }
        self.init_attempted = true;
        if let Ok((stream, handle)) = OutputStream::try_default() {
            self.inner = Some(AudioInner {
                _stream: stream,
                stream_handle: handle,
            });
        }
    }

    pub fn play(&mut self, category: SoundCategory) {
        let sounds = category.sounds();
        self.play_from(sounds);
    }

    pub fn play_gendered(&mut self, category: SoundCategory, gender: Gender) {
        let sounds = category.gendered_sounds(gender);
        self.play_from(sounds);
    }

    fn play_from(&mut self, sounds: &[&'static [u8]]) {
        self.ensure_init();
        let Some(ref inner) = self.inner else {
            return;
        };
        let index = rand::rng().random_range(0..sounds.len());
        let data = sounds[index];
        let cursor = Cursor::new(data);
        if let Ok(source) = Decoder::new(cursor) {
            if let Ok(sink) = Sink::try_new(&inner.stream_handle) {
                sink.append(source);
                sink.detach();
            }
        }
    }
}

// ── Tests ───────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    const ALL_CATEGORIES: [SoundCategory; 6] = [
        SoundCategory::Death,
        SoundCategory::Acknowledge,
        SoundCategory::Action,
        SoundCategory::Alarm,
        SoundCategory::Ui,
        SoundCategory::BuildingSelect,
    ];

    const ALL_GENDERS: [Gender; 2] = [Gender::Male, Gender::Female];

    #[test]
    fn all_categories_have_sounds() {
        for cat in ALL_CATEGORIES {
            assert!(
                !cat.sounds().is_empty(),
                "{cat:?} has no sounds",
            );
        }
    }

    #[test]
    fn all_gendered_categories_have_sounds() {
        for cat in ALL_CATEGORIES {
            for gender in ALL_GENDERS {
                assert!(
                    !cat.gendered_sounds(gender).is_empty(),
                    "{cat:?} / {gender:?} has no sounds",
                );
            }
        }
    }

    #[test]
    fn all_sounds_decode_successfully() {
        for cat in ALL_CATEGORIES {
            for (i, data) in cat.sounds().iter().enumerate() {
                let cursor = Cursor::new(*data);
                Decoder::new(cursor).unwrap_or_else(|e| {
                    panic!("{cat:?} sound {i} failed to decode: {e}");
                });
            }
        }
    }

    #[test]
    fn all_gendered_sounds_decode_successfully() {
        for cat in ALL_CATEGORIES {
            for gender in ALL_GENDERS {
                for (i, data) in cat.gendered_sounds(gender).iter().enumerate() {
                    let cursor = Cursor::new(*data);
                    Decoder::new(cursor).unwrap_or_else(|e| {
                        panic!("{cat:?} / {gender:?} sound {i} failed to decode: {e}");
                    });
                }
            }
        }
    }
}
