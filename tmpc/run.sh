#!/bin/bash
# after = this tree; before = the tracker of dev
brew install -q ffmpeg > /dev/null 2>&1
(time bash tmpc/clips.sh) 2>&1 | sed 's/^/DBG /'
CLIPS=$(for f in clips/*; do n=$(basename $f); printf '%s=%s,' ${n%.*} $PWD/$f; done | sed 's/,$//'); export CLIPS OUT=$PWD/out
mkdir -p out
echo "DBG after"; cargo test --locked -p bae acceptance::camera_tracker::probe_clips -- --nocapture
echo "DBG before"; git fetch -q --depth 1 origin dev; git checkout -q FETCH_HEAD -- crates/bae-motion/src/camera_track crates/bae-ui-motion/src/tracker
cargo test --locked -p bae acceptance::camera_tracker::probe_clips -- --nocapture
