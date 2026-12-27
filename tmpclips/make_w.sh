#!/bin/bash
cd "$(dirname "$0")/c"; rm -f *
F="ffmpeg -v error -y"; V(){ echo "-f lavfi -i testsrc2=s=160x90:r=$1:d=$2"; }; A(){ echo "-f lavfi -i sine=f=440:r=48000:d=$1"; }; X="-c:v libx264 -preset ultrafast -pix_fmt yuv420p"
$F $(V 25 4) $(A 4) $X -c:a aac 01_cfr25.mp4 &
$F $(V 30 4) $(A 4) -vf "select='not(eq(mod(n,7),3)+eq(mod(n,11),5))'" -fps_mode vfr $X -c:a aac -video_track_timescale 90000 02_phone_vfr.mp4 &
$F $(V 60 12) -vf "select='lt(n,60)+eq(n,150)+eq(n,300)+gte(n,480)*lt(n,540)+eq(n,600)'" -fps_mode vfr $X -video_track_timescale 90000 03_screen_vfr_gaps.mp4 &
$F $(V 30 4) $(A 4) $X -c:a aac -movflags frag_keyframe+empty_moov+default_base_moof -f mp4 pipe:1 > 04_fragmented_no_length.mp4 &
$F $(V 30 4) $(A 4) -c:v libvpx-vp9 -deadline realtime -cpu-used 8 -c:a libopus -f webm pipe:1 > 05_no_length.webm &
wait
$F $(V 25 4) $(A 9) $X -c:a aac 06_sound_longer.mp4 &
$F $(V 25 9) $(A 4) $X -c:a aac 07_picture_longer.mp4 &
$F -itsoffset 1.5 $(V 25 4) $(A 5.5) -map 0:v -map 1:a $X -c:a aac 08_picture_starts_late.mp4 &
$F $(V 25 4) -itsoffset 1.5 $(A 3) -map 0:v -map 1:a $X -c:a aac 09_sound_starts_late.mp4 &
( $F $(V 25 8) $(A 8) $X -g 100 -bf 2 -c:a aac ../base.mp4 && $F -ss 2.2 -i ../base.mp4 -c copy 10_cut_without_encoding.mp4; rm -f ../base.mp4 ) &
wait
$F $(V 25 4) $(A 4) -c:v libx265 -preset ultrafast -x265-params log-level=error -tag:v hvc1 -c:a aac 11_h265.mp4 &
$F $(V 60000/1001 4) $(A 4) $X -bf 3 -c:a aac 12_5994_b_frames.mov &
$F $(V 25 4) $(A 4) $X -c:a aac 13.mkv &
$F $(A 7) -c:a libmp3lame -q:a 5 -write_xing 0 14_vbr_no_header.mp3 &
$F $(V 25 0.04) $(A 6) $X -c:a aac 15_cover_and_sound.mp4 &
$F $(V 120 4) $(A 4) $X -c:a aac 16_120fps.mp4 &
wait
python3 - <<'EOF'
import struct
b=bytearray(open('01_cfr25.mp4','rb').read()); i=b.find(b'mvhd'); ts,d=struct.unpack('>II',b[i+16:i+24]); b[i+20:i+24]=struct.pack('>I',ts*10); open('17_header_says_10s.mp4','wb').write(b)
EOF
for f in *; do echo "$f: $(ffprobe -v error -show_entries stream=codec_type,avg_frame_rate,r_frame_rate,nb_frames,duration,start_time:format=duration -of csv=p=0 "$f" | tr '\n' ' ')"; done; du -sh .
