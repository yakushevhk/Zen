#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
export DISPLAY="${DISPLAY:-:0}"
for test in \
  servo_engine_loads_js_css_input_resize_and_multiple_tabs \
  servo_private_storage_is_isolated_from_persistent_profile \
  servo_container_field_does_not_isolate_storage_repro \
  servo_stop_cancels_pending_delayed_navigation_repro \
  servo_public_wpt_dom_subset \
  servo_remote_gate_blocks_navigation_and_redirect_but_not_subresources \
  servo_invalid_tls_loopback_is_rejected \
  servo_remote_websocket_is_denied_but_loopback_works \
  servo_beforeunload_stay_and_leave_gate_navigation \
  servo_fullscreen_events_reach_embedder \
  servo_dark_canvas_fallback_preserves_explicit_author_background \
  servo_theme_reaches_existing_and_new_tabs_and_zoom_applies \
  servo_history_traversal_preserves_page_state_and_forward \
  servo_find_count_and_selection_stepping \
  servo_file_protocol_is_denied_to_web_content_but_not_embedder \
  servo_protocol_boundary_denies_content_data_and_privileged_schemes \
  servo_persistent_storage_survives_restarts_and_clears
do
  cargo test -p zen-tests "tests::$test" -- --ignored --exact --nocapture
done
