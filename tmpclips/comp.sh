#!/bin/bash
# On the Windows runner: the tests of the sound branch, then the optional decoder in a home of its own.
export BAE_HOME="$RUNNER_TEMP/home"; mkdir -p "$BAE_HOME"
cargo test --locked --no-fail-fast -p bae-media --lib --test audio --test movie_audio --test trim_sound --test trim_movie
printf '#[test]\nfn install() { bae_media::component::install().unwrap(); assert!(bae_media::component::installed()); }\n' > crates/bae-media/tests/zz_install.rs
cargo test --locked -p bae-media --test zz_install && cargo test --locked -p bae-media --test audio -- --ignored component_sound --nocapture
rm crates/bae-media/tests/zz_install.rs
cargo clippy --locked --no-deps -p bae-media --all-targets -- -D warnings
