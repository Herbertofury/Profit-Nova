# Build from existing tools

Primary-source research refreshed November 28, 2026. Candidates are integration targets, not adopted runtime dependencies. Test the exact shipped versions, capabilities and licenses.

| Workflow | Reusable candidate | Decision |
| --- | --- | --- |
| Produce and validate original video | [FFmpeg and ffprobe](https://ffmpeg.org/ffprobe.html), [whisper.cpp](https://github.com/ggml-org/whisper.cpp) | Prefer reproducible local render/probe and human-reviewed captions. Keep model and binary pins separate; review build-specific redistribution terms. |
| Export a companion printable | [Typst](https://github.com/typst/typst), [resvg](https://github.com/linebender/resvg) | Prefer source plus deterministic print output and local previews. |
| Creator platform handoff | [YouTube Data API](https://developers.google.com/youtube/v3), [Etsy OpenAPI](https://developers.etsy.com/documentation/) | Offline export first. Official authorized APIs only if connected later. Human review and approval before publish/listing activation. No scraping, bulk account workflows or fake engagement. |
| Desktop and web QA | [Playwright](https://github.com/microsoft/playwright), [Appium](https://github.com/appium/appium), [WinCore](https://github.com/appium/appium-wincore-driver) | Browser context is not a host security boundary. Use disposable test environments and client-authorized fixtures only. |
| Mobile and game QA | [Maestro](https://github.com/mobile-dev-inc/Maestro), [XCUITest](https://appium.github.io/appium-xcuitest-driver/latest/), [GdUnit4](https://github.com/godot-gdunit-labs/gdUnit4) | Test simulator/device distinctions and entitlement prerequisites. Use game-engine tests before physical GPU and hardware acceptance. |
| Intake and shared workspaces | [JSON Forms](https://github.com/eclipsesource/jsonforms), [Supabase](https://github.com/supabase/supabase) | Use a validated local schema first. Add per-workspace auth only once cross-user data isolation and role tests exist. |
| Paper/market research | [QuantConnect LEAN](https://github.com/QuantConnect/Lean), [Freqtrade](https://github.com/freqtrade/freqtrade), [Rotki](https://github.com/rotki/rotki) | Historical replay, dry-run, or read-only portfolio comparisons; isolate live credentials and real assets from these workflows. |
| Native shell and optional visual world | [Tauri](https://github.com/tauri-apps/tauri), [Bevy](https://bevy.org/news/bevy-0-20/), [Hermes Agent](https://github.com/NousResearch/hermes-agent) | Preserve v39 direction. Pin adapters and validate permission/event boundaries; do not grant agents generic commands or release authority. |
