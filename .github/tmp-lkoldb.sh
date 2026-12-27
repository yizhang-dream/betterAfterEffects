sudo apt-get update -q >/dev/null; sudo apt-get install -y -q libfontconfig1-dev libasound2-dev >/dev/null
cargo test --release -p bae-script --test scripts tmp_measure -- --nocapture 2>&1 | grep -E "MEASURED|^error|panicked|result" -A3
