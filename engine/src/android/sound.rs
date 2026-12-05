//! Reproducción de sonidos PCM (16 bits mono) con `android.media.AudioTrack` a través de JNI.
//! Cada sonido se carga entero en un AudioTrack estático; los que ya terminaron se liberan al reproducir otro.

use jni::objects::{GlobalRef, JObject, JValue};
use jni::{JNIEnv, JavaVM};
use std::time::{Duration, Instant};
use winit::platform::android::activity::AndroidApp;

pub struct SoundPlayer {
    vm: JavaVM,
    tracks: Vec<(GlobalRef, Instant)>,
}

fn release(env: &mut JNIEnv, track: &GlobalRef) {
    let obj: &JObject = track.as_obj();
    for m in ["stop", "release"] {
        if env.call_method(obj, m, "()V", &[]).is_err() {
            let _ = env.exception_clear();
        }
    }
}

impl SoundPlayer {
    pub fn new(app: &AndroidApp) -> Option<Self> {
        let vm = unsafe { JavaVM::from_raw(app.vm_as_ptr() as *mut _) }.ok()?;
        Some(Self { vm, tracks: Vec::new() })
    }

    /// Para y libera todo lo que suena.
    pub fn stop_all(&mut self) {
        let Ok(mut env) = self.vm.attach_current_thread() else { return };
        for (t, _) in self.tracks.drain(..) {
            release(&mut env, &t);
        }
    }

    /// Reproduce `pcm` a `rate` Hz con `volume` (0..1).
    pub fn play(&mut self, pcm: &[i16], rate: u32, volume: f32) -> Result<(), String> {
        if pcm.is_empty() {
            return Err("sonido vacio".into());
        }
        let mut env = self.vm.attach_current_thread().map_err(|e| e.to_string())?;
        // Libera lo que ya acabó (o lo más viejo si hay demasiados).
        let now = Instant::now();
        let mut keep = Vec::new();
        for (t, end) in self.tracks.drain(..) {
            if end <= now {
                release(&mut env, &t);
            } else {
                keep.push((t, end));
            }
        }
        while keep.len() > 12 {
            let (t, _) = keep.remove(0);
            release(&mut env, &t);
        }
        self.tracks = keep;
        let result = (|| -> jni::errors::Result<GlobalRef> {
            let cls = env.find_class("android/media/AudioTrack")?;
            // STREAM_MUSIC = 3, CHANNEL_OUT_MONO = 4, ENCODING_PCM_16BIT = 2, MODE_STATIC = 0.
            let track = env.new_object(
                cls,
                "(IIIIII)V",
                &[JValue::Int(3), JValue::Int(rate as i32), JValue::Int(4), JValue::Int(2), JValue::Int((pcm.len() * 2) as i32), JValue::Int(0)],
            )?;
            let arr = env.new_short_array(pcm.len() as i32)?;
            env.set_short_array_region(&arr, 0, pcm)?;
            let arr = JObject::from(arr);
            env.call_method(&track, "write", "([SII)I", &[JValue::Object(&arr), JValue::Int(0), JValue::Int(pcm.len() as i32)])?;
            if volume < 0.999 {
                env.call_method(&track, "setVolume", "(F)I", &[JValue::Float(volume)])?;
            }
            env.call_method(&track, "play", "()V", &[])?;
            env.new_global_ref(&track)
        })();
        match result {
            Ok(g) => {
                let secs = pcm.len() as f32 / rate.max(1) as f32;
                self.tracks.push((g, now + Duration::from_secs_f32(secs + 0.4)));
                Ok(())
            }
            Err(e) => {
                let _ = env.exception_clear();
                Err(e.to_string())
            }
        }
    }
}
