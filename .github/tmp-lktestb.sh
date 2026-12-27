sudo apt-get update -q >/dev/null; sudo apt-get install -y -q libfontconfig1-dev libasound2-dev >/dev/null
cargo test -p bae-motion --test commands --test spatial_default --test on_proposals --test two_people --test take_over --no-fail-fast; cargo test -p bae-script --test scripts; cargo test -p bae-anim --lib; cargo clippy -p bae-motion -p bae-script -p bae-anim --all-targets -- -D warnings
