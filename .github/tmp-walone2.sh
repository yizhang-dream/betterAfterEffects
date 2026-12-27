for t in tests::dialog_strings_have_chinese timeline::tests::mask_row::the_mode_is_picked_in_the_row; do cargo test -p bae-ui-motion --lib -- --exact $t; done
cargo test -p bae-ui-motion --lib -- chinese mask_row
cargo clippy -p bae-ui-motion --all-targets -- -D warnings
