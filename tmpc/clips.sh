#!/bin/bash
# The clips of the comparison, read from the web, as ProRes.
mkdir -p clips; D=https://media.xiph.org/video/derf
f() { ffmpeg -v error -nostdin -y -i "$2" -vf "select=gte(n\,$3)*not(mod(n-$3\,$4)),setpts=N/$6/TB,scale='min(1920,iw)':-2:flags=lanczos,crop=trunc(iw/2)*2:trunc(ih/2)*2" -r $6 -frames:v $5 -c:v prores_ks -profile:v 2 -pix_fmt yuv422p10le -colorspace bt709 -color_primaries bt709 -color_trc bt709 clips/$1.mov || echo "CLIP $1 failed"; }
f aerial_push $D/y4m/in_to_tree_420_720p50.y4m 0 2 150 25 & f aerial_side $D/y4m/old_town_cross_420_720p50.y4m 0 2 150 25 &
f pan_walker $D/y4m/720p50_shields_ter.y4m 20 2 150 25 & f pan_city $D/y4m/720p5994_stockholm_ter.y4m 20 2 150 30 &
f pan_tractor $D/y4m/tractor_1080p25.y4m 0 1 150 25 & f zoom_station $D/y4m/station2_1080p25.y4m 0 1 150 25 &
f static_people $D/y4m/pedestrian_area_1080p25.y4m 0 1 150 25 & f truck_runners $D/y4m/park_joy_1080p50.y4m 0 2 150 25 & wait
W=_4096x2160_60fps_10bit_420.webm
f market_dolly $D/webm/Netflix_FoodMarket$W 120 2 120 30 & f driving $D/webm/Netflix_DrivingPOV$W 0 2 120 30 & f aerial_drone $D/webm/Netflix_Aerial$W 0 2 120 30 &
f fountain $D/webm/Netflix_ToddlerFountain$W 0 2 120 30 & f square $D/webm/Netflix_SquareAndTimelapse$W 0 2 120 30 &
python3 tmpc/davis.py lucia hike car-roundabout > /dev/null &
T=https://webshare.cvg.cit.tum.de/g/rgbd/dataset/freiburg3/rgbd_dataset_freiburg3
python3 tmpc/tum.py ${T}_structure_notexture_far.tgz tum/wall 60 150 & python3 tmpc/tum.py ${T}_long_office_household.tgz tum/desk 300 150 &
ffmpeg -v error -nostdin -y -ss 760 -t 20 -i https://archive.org/download/komarow_odysee/komarow-osada-Poland-winter-2024.mp4 -c copy -an clips/walk_street.mp4 & wait
f handheld_follow "davis/lucia/%05d.jpg" 0 1 200 24 & f handheld_hike "davis/hike/%05d.jpg" 0 1 200 24 & f orbit_car "davis/car-roundabout/%05d.jpg" 0 1 200 24 &
f wall "tum/wall/%05d.png" 0 1 150 30 & f desk "tum/desk/%05d.png" 0 1 150 30 & wait
ls -la clips
