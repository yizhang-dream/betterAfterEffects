mkdir -p out; cargo build --release -p bae -p bae-aex-runner && cp target/release/bae.exe target/release/bae-aex-runner.exe out/; ls -la out
