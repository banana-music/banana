# Opus test files

Generated tones, no recorded audio. Made with ffmpeg 8.0.1 (libopus):

```
X="-map_metadata -1 -fflags +bitexact -flags:a +bitexact"
ffmpeg -f lavfi -i "aevalsrc=0.5*sin(2*PI*(200*t+225*t*t))|0.25*sin(2*PI*500*t):s=48000:d=3" -c:a libopus -b:a 64k $X sweep.opus
ffmpeg -f lavfi -i "aevalsrc=0.2*sin(2*PI*300*t)|0.2*sin(2*PI*400*t)|0.2*sin(2*PI*500*t)|0.1*sin(2*PI*60*t)|0.2*sin(2*PI*600*t)|0.2*sin(2*PI*700*t):s=48000:d=0.2:c=5.1" -c:a libopus -b:a 96k $X surround.opus
```

- `sweep.opus`: 3 seconds, stereo, 312 samples of padding at the start. The left channel rises from 200 to 1550 Hz, so audio that is a few samples off does not match. The last page holds a single packet.
- `surround.opus`: 0.2 seconds, 5.1 channels, which Banana cannot play.
