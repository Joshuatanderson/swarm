use rand::Rng;
use rodio::{Decoder, OutputStream, OutputStreamHandle, Sink};
use std::io::Cursor;

// ── Sound categories ────────────────────────────────────────────────────────

#[derive(Debug, Clone, Copy)]
#[allow(dead_code)]
pub enum SoundCategory {
    Death,
    Acknowledge,
    Action,
    Alarm,
    Ui,
}

impl SoundCategory {
    pub fn sounds(self) -> &'static [&'static [u8]] {
        match self {
            SoundCategory::Death => &DEATH_SOUNDS,
            SoundCategory::Acknowledge => &ACKNOWLEDGE_SOUNDS,
            SoundCategory::Action => &ACTION_SOUNDS,
            SoundCategory::Alarm => &ALARM_SOUNDS,
            SoundCategory::Ui => &UI_SOUNDS,
        }
    }
}

// ── Embedded sound data ─────────────────────────────────────────────────────

static DEATH_SOUNDS: [&[u8]; 12] = [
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

static ACKNOWLEDGE_SOUNDS: [&[u8]; 5] = [
    include_bytes!("../assets/sounds/voice_acknowledge/my_lord_1.ogg"),
    include_bytes!("../assets/sounds/voice_acknowledge/my_lord_2.ogg"),
    include_bytes!("../assets/sounds/voice_acknowledge/what_is_it_1.ogg"),
    include_bytes!("../assets/sounds/voice_acknowledge/what_is_it_2.ogg"),
    include_bytes!("../assets/sounds/voice_acknowledge/what_is_it_3.ogg"),
];

static ACTION_SOUNDS: [&[u8]; 27] = [
    include_bytes!("../assets/sounds/voice_action/attack_1.ogg"),
    include_bytes!("../assets/sounds/voice_action/attack_2.ogg"),
    include_bytes!("../assets/sounds/voice_action/build_1.ogg"),
    include_bytes!("../assets/sounds/voice_action/build_2.ogg"),
    include_bytes!("../assets/sounds/voice_action/fish_1.ogg"),
    include_bytes!("../assets/sounds/voice_action/fish_2.ogg"),
    include_bytes!("../assets/sounds/voice_action/garrison_1.ogg"),
    include_bytes!("../assets/sounds/voice_action/garrison_2.ogg"),
    include_bytes!("../assets/sounds/voice_action/gather_together_1.ogg"),
    include_bytes!("../assets/sounds/voice_action/gather_together_2.ogg"),
    include_bytes!("../assets/sounds/voice_action/go_out_against_1.ogg"),
    include_bytes!("../assets/sounds/voice_action/go_out_against_2.ogg"),
    include_bytes!("../assets/sounds/voice_action/heal_1.ogg"),
    include_bytes!("../assets/sounds/voice_action/heal_2.ogg"),
    include_bytes!("../assets/sounds/voice_action/herd_1.ogg"),
    include_bytes!("../assets/sounds/voice_action/herd_2.ogg"),
    include_bytes!("../assets/sounds/voice_action/hunt_1.ogg"),
    include_bytes!("../assets/sounds/voice_action/march_1.ogg"),
    include_bytes!("../assets/sounds/voice_action/march_2.ogg"),
    include_bytes!("../assets/sounds/voice_action/repair_1.ogg"),
    include_bytes!("../assets/sounds/voice_action/repair_2.ogg"),
    include_bytes!("../assets/sounds/voice_action/retreat_1.ogg"),
    include_bytes!("../assets/sounds/voice_action/retreat_2.ogg"),
    include_bytes!("../assets/sounds/voice_action/walk_1.ogg"),
    include_bytes!("../assets/sounds/voice_action/walk_2.ogg"),
    include_bytes!("../assets/sounds/voice_action/work_land_1.ogg"),
    include_bytes!("../assets/sounds/voice_action/work_land_2.ogg"),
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

// ── AudioEngine ─────────────────────────────────────────────────────────────

pub struct AudioEngine {
    _stream: OutputStream,
    stream_handle: OutputStreamHandle,
}

impl AudioEngine {
    pub fn new() -> Option<Self> {
        let (stream, handle) = OutputStream::try_default().ok()?;
        Some(Self {
            _stream: stream,
            stream_handle: handle,
        })
    }

    pub fn play(&self, category: SoundCategory) {
        let sounds = category.sounds();
        let index = rand::rng().random_range(0..sounds.len());
        let data = sounds[index];
        let cursor = Cursor::new(data);
        if let Ok(source) = Decoder::new(cursor) {
            if let Ok(sink) = Sink::try_new(&self.stream_handle) {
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

    const ALL_CATEGORIES: [SoundCategory; 5] = [
        SoundCategory::Death,
        SoundCategory::Acknowledge,
        SoundCategory::Action,
        SoundCategory::Alarm,
        SoundCategory::Ui,
    ];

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
}
