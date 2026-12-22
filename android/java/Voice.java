package com.rustbox.phone;

import android.Manifest;
import android.app.Activity;
import android.content.Context;
import android.content.pm.PackageManager;
import android.media.AudioAttributes;
import android.media.AudioDeviceInfo;
import android.media.AudioFormat;
import android.media.AudioManager;
import android.media.AudioRecord;
import android.media.AudioTrack;
import android.media.MediaRecorder;
import android.media.audiofx.AcousticEchoCanceler;
import android.media.audiofx.NoiseSuppressor;
import android.net.wifi.WifiManager;
import android.os.Process;
import android.util.Log;

/**
 * Microphone and speaker of the phone for the voice link. Rust decides what runs
 * (MainActivity.voice), the two threads here move 10 ms blocks between Android and Rust.
 */
final class Voice {
    static final int SPEAKER = 1;
    static final int MIC = 2;
    static final int PERMISSION_REQUEST = 7301;

    private static final int RATE = 48000;
    private static final int BLOCK = 480;
    private static final String TAG = "RustBoxVoice";

    /** A block recorded by the microphone. */
    private static native void mic(short[] block, int count);
    /** Fill the block with the next sound of the PC. */
    private static native void speaker(short[] block, int count);
    /** A part failed or was refused: 1 = no permission, 2 = microphone, 3 = speaker. */
    private static native void failed(int what);
    /** Output buffer of the speaker in milliseconds. */
    private static native void outputDelay(int ms);

    private static Worker micThread;
    private static Worker speakerThread;
    private static int running;
    private static WifiManager.WifiLock wifi;

    private abstract static class Worker extends Thread {
        volatile boolean stop;

        Worker(String name) {
            super(name);
        }

        void finish() {
            stop = true;
            try {
                join(500);
            } catch (InterruptedException e) {
                Thread.currentThread().interrupt();
            }
        }
    }

    private Voice() {}

    /** UI thread only. */
    static void set(Activity activity, int flags) {
        if ((flags & MIC) != 0
                && activity.checkSelfPermission(Manifest.permission.RECORD_AUDIO) != PackageManager.PERMISSION_GRANTED) {
            activity.requestPermissions(new String[] {Manifest.permission.RECORD_AUDIO}, PERMISSION_REQUEST);
            flags &= ~MIC;
        }
        if (flags == running) {
            return;
        }
        boolean mic = (flags & MIC) != 0;
        boolean speaker = (flags & SPEAKER) != 0;
        // the call mode (echo cancelling) belongs to both directions: restart them together
        stopThreads();
        running = flags;
        AudioManager am = (AudioManager) activity.getSystemService(Context.AUDIO_SERVICE);
        am.setMode(mic ? AudioManager.MODE_IN_COMMUNICATION : AudioManager.MODE_NORMAL);
        am.setSpeakerphoneOn(mic && !hasHeadset(am));
        activity.setVolumeControlStream(
                mic ? AudioManager.STREAM_VOICE_CALL : speaker ? AudioManager.STREAM_MUSIC : AudioManager.USE_DEFAULT_STREAM_TYPE);
        keepWifiAwake(activity, mic || speaker);
        if (speaker) {
            speakerThread = new SpeakerThread(mic);
            speakerThread.start();
        }
        if (mic) {
            micThread = new MicThread();
            micThread.start();
        }
    }

    /** Power saving parks the Wi-Fi radio between packets, which is heard as gaps. */
    private static void keepWifiAwake(Activity activity, boolean on) {
        if (wifi == null) {
            WifiManager wm = (WifiManager) activity.getApplicationContext().getSystemService(Context.WIFI_SERVICE);
            // 4 = WIFI_MODE_FULL_LOW_LATENCY (Android 10+), not in the oldest SDK we compile with
            int mode = android.os.Build.VERSION.SDK_INT >= 29 ? 4 : WifiManager.WIFI_MODE_FULL_HIGH_PERF;
            wifi = wm.createWifiLock(mode, "rustbox:voice");
            wifi.setReferenceCounted(false);
        }
        if (on) {
            wifi.acquire();
        } else if (wifi.isHeld()) {
            wifi.release();
        }
    }

    static void permissionResult(Activity activity, int request, int[] results, int wanted) {
        if (request != PERMISSION_REQUEST) {
            return;
        }
        if (results.length > 0 && results[0] == PackageManager.PERMISSION_GRANTED) {
            set(activity, wanted);
        } else {
            failed(1);
        }
    }

    private static void stopThreads() {
        if (micThread != null) {
            micThread.finish();
            micThread = null;
        }
        if (speakerThread != null) {
            speakerThread.finish();
            speakerThread = null;
        }
    }

    private static boolean hasHeadset(AudioManager am) {
        for (AudioDeviceInfo d : am.getDevices(AudioManager.GET_DEVICES_OUTPUTS)) {
            switch (d.getType()) {
                case AudioDeviceInfo.TYPE_WIRED_HEADSET:
                case AudioDeviceInfo.TYPE_WIRED_HEADPHONES:
                case AudioDeviceInfo.TYPE_USB_DEVICE:
                    return true;
                default:
                    break;
            }
        }
        return false;
    }

    private static final class MicThread extends Worker {
        MicThread() {
            super("rustbox-mic");
        }

        @Override
        public void run() {
            Process.setThreadPriority(Process.THREAD_PRIORITY_URGENT_AUDIO);
            AudioRecord rec = null;
            AcousticEchoCanceler echo = null;
            NoiseSuppressor noise = null;
            try {
                int min = AudioRecord.getMinBufferSize(RATE, AudioFormat.CHANNEL_IN_MONO, AudioFormat.ENCODING_PCM_16BIT);
                rec = new AudioRecord(MediaRecorder.AudioSource.VOICE_COMMUNICATION, RATE,
                        AudioFormat.CHANNEL_IN_MONO, AudioFormat.ENCODING_PCM_16BIT, Math.max(min, BLOCK * 2 * 4));
                if (AcousticEchoCanceler.isAvailable()) {
                    echo = AcousticEchoCanceler.create(rec.getAudioSessionId());
                    if (echo != null) {
                        echo.setEnabled(true);
                    }
                }
                if (NoiseSuppressor.isAvailable()) {
                    noise = NoiseSuppressor.create(rec.getAudioSessionId());
                    if (noise != null) {
                        noise.setEnabled(true);
                    }
                }
                rec.startRecording();
                short[] block = new short[BLOCK];
                while (!stop) {
                    int n = rec.read(block, 0, BLOCK);
                    if (n < 0) {
                        throw new IllegalStateException("read " + n);
                    }
                    mic(block, n);
                }
                rec.stop();
            } catch (RuntimeException e) {
                Log.w(TAG, "microphone", e);
                failed(2);
            } finally {
                if (echo != null) {
                    echo.release();
                }
                if (noise != null) {
                    noise.release();
                }
                if (rec != null) {
                    rec.release();
                }
            }
        }
    }

    private static final class SpeakerThread extends Worker {
        private final boolean call;

        SpeakerThread(boolean call) {
            super("rustbox-speaker");
            this.call = call;
        }

        @Override
        public void run() {
            Process.setThreadPriority(Process.THREAD_PRIORITY_URGENT_AUDIO);
            AudioTrack track = null;
            try {
                int min = AudioTrack.getMinBufferSize(RATE, AudioFormat.CHANNEL_OUT_MONO, AudioFormat.ENCODING_PCM_16BIT);
                track = new AudioTrack.Builder()
                        .setAudioAttributes(new AudioAttributes.Builder()
                                .setUsage(call ? AudioAttributes.USAGE_VOICE_COMMUNICATION : AudioAttributes.USAGE_MEDIA)
                                .setContentType(call ? AudioAttributes.CONTENT_TYPE_SPEECH : AudioAttributes.CONTENT_TYPE_MUSIC)
                                .build())
                        .setAudioFormat(new AudioFormat.Builder()
                                .setEncoding(AudioFormat.ENCODING_PCM_16BIT)
                                .setSampleRate(RATE)
                                .setChannelMask(AudioFormat.CHANNEL_OUT_MONO)
                                .build())
                        .setBufferSizeInBytes(Math.max(min, BLOCK * 2 * 2))
                        .setPerformanceMode(AudioTrack.PERFORMANCE_MODE_LOW_LATENCY)
                        .build();
                track.play();
                outputDelay(track.getBufferSizeInFrames() * 1000 / RATE);
                short[] block = new short[BLOCK];
                while (!stop) {
                    speaker(block, BLOCK);
                    int n = track.write(block, 0, BLOCK);
                    if (n < 0) {
                        throw new IllegalStateException("write " + n);
                    }
                }
                track.pause();
                track.flush();
            } catch (RuntimeException e) {
                Log.w(TAG, "speaker", e);
                failed(3);
            } finally {
                if (track != null) {
                    track.release();
                }
            }
        }
    }
}
