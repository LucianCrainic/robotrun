// The sound at the end of a run (Settings → Notifications): two short notes,
// rising when every test passed and falling otherwise. Synthesized, so there
// is no file to ship. A browser starts audio only after a click or key press
// on the page, so the first one prepares it.
import { usePrefs } from "./prefs";

let audio: AudioContext | null = null;

function context() {
  audio ??= new AudioContext();
  if (audio.state === "suspended") void audio.resume().catch(() => {});
  return audio;
}

export function playRunSound(passed: boolean) {
  try {
    const ctx = context();
    const start = ctx.currentTime + 0.02;
    (passed ? [587.33, 880] : [440, 293.66]).forEach((frequency, i) => {
      const at = start + i * 0.16;
      const tone = ctx.createOscillator();
      const volume = ctx.createGain();
      tone.type = "sine";
      tone.frequency.value = frequency;
      volume.gain.setValueAtTime(0, at);
      volume.gain.linearRampToValueAtTime(0.18, at + 0.015);
      volume.gain.exponentialRampToValueAtTime(0.001, at + 0.42);
      tone.connect(volume).connect(ctx.destination);
      tone.start(at);
      tone.stop(at + 0.45);
    });
  } catch {
    /* no audio device */
  }
}

/** Prepare audio on a user gesture, once a sound is wanted. */
export function prepareSound() {
  const unlock = () => {
    if (usePrefs.getState().runSound !== "off" && audio?.state !== "running") {
      try {
        context();
      } catch {
        /* no audio device */
      }
    }
  };
  window.addEventListener("pointerdown", unlock);
  window.addEventListener("keydown", unlock);
}
