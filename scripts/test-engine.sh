#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
export DISPLAY="${DISPLAY:-:0}"
for test in \
  servo_engine_loads_js_css_input_resize_and_multiple_tabs \
  servo_private_storage_is_isolated_from_persistent_profile \
  servo_public_wpt_dom_subset
do
  cargo test -p zen-tests "tests::$test" -- --ignored --exact --nocapture
done
