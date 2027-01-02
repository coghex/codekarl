"""Guard inventory entries: demographic, application UI/window and self-claimed guards."""

from catalog_fix import (
    ACTIVATION_WATCH,
    APP_SOURCES,
    DEMO_RULE,
    FIXTURE_COPY,
    OWNER_RULE,
    SUPERVISOR,
    TOOLCHAIN_FILES,
    Guard,
)
from catalog_guards_core import GUARDS_CORE
from catalog_guards_sim import GUARDS_SIM

GUARDS_APP: tuple[Guard, ...] = (
    # CK-456/457: these demographic tests read their shipped data directly.
    Guard("crates/economy/src/births.rs", "economy.core", ("assets/game/economy.toml",)),
    Guard("crates/economy/src/births/tests.rs", "economy.core", ("assets/game/economy.toml",)),
    Guard(
        "crates/economy/src/births/tests/delivery.rs", "economy.core", ("assets/game/economy.toml",)
    ),
    Guard(
        "crates/economy-consumption/src/clothing.rs", "economy.core", ("assets/game/economy.toml",)
    ),
    Guard("crates/economy/src/cold.rs", "economy.core", ("assets/game/economy.toml",)),
    Guard("crates/economy/src/condition_seed.rs", "economy.core", ("assets/game/diseases.toml",)),
    Guard("crates/economy/src/condition_start.rs", "economy.core", ("assets/game/diseases.toml",)),
    Guard(
        "crates/economy/src/deaths.rs",
        "economy.core",
        ("assets/game/causes.toml", "assets/game/economy.toml"),
    ),
    Guard(
        "crates/economy/src/deaths/tests.rs",
        "economy.core",
        ("assets/game/causes.toml", "assets/game/economy.toml"),
    ),
    Guard(
        "crates/economy/src/deaths/tests/rates.rs",
        "economy.core",
        ("assets/game/causes.toml", "assets/game/economy.toml"),
    ),
    Guard(
        "crates/economy/src/deaths/tests/credits.rs",
        "economy.core",
        ("assets/game/causes.toml", "assets/game/economy.toml"),
    ),
    Guard("crates/economy/src/disease.rs", "economy.core", ("assets/game/diseases.toml",)),
    Guard("crates/economy/src/disease/opening.rs", "economy.core", ("assets/game/diseases.toml",)),
    Guard("crates/economy/src/disease/factors.rs", "economy.core", ("assets/game/diseases.toml",)),
    Guard("crates/economy/src/disease/tests.rs", "economy.core", ("assets/game/diseases.toml",)),
    Guard(
        "crates/economy/src/disease/tests/support.rs",
        "economy.core",
        ("assets/game/diseases.toml",),
    ),
    Guard(
        "crates/economy/src/disease/tests/transitions.rs",
        "economy.core",
        ("assets/game/diseases.toml",),
    ),
    Guard(
        "crates/economy/src/disease/tests/factors.rs",
        "economy.core",
        ("assets/game/diseases.toml",),
    ),
    Guard(
        "crates/economy/src/disease/tests/opening.rs",
        "economy.core",
        ("assets/game/diseases.toml",),
    ),
    Guard("crates/economy/src/disease_data.rs", "economy.core", ("assets/game/diseases.toml",)),
    Guard("crates/economy/src/weight.rs", "economy.core", ("assets/game/economy.toml",)),
    Guard("crates/economy/src/body.rs", "economy.core", ("assets/game/economy.toml",)),
    Guard("crates/economy/src/body/tests.rs", "economy.core", ("assets/game/economy.toml",)),
    Guard(
        "crates/economy/src/body/tests/strength_and_growth.rs",
        "economy.core",
        ("assets/game/economy.toml",),
    ),
    Guard(
        "crates/economy/src/food_energy/tests/system_and_meal_checks.rs",
        "economy.core",
        ("assets/game/economy.toml",),
    ),
    # CK-454: class, recipe and upkeep witnesses read the shipped economy rules.
    Guard(
        "crates/economy-production/src/recipe/tests/input_allocation.rs",
        "economy.core",
        ("assets/game/economy.toml",),
    ),
    Guard(
        "crates/economy-production/src/recipe_batch.rs",
        "economy.core",
        ("assets/game/economy.toml",),
    ),
    Guard(
        "crates/economy-production/src/supply/tests/support.rs",
        "economy.core",
        ("assets/game/economy.toml",),
    ),
    Guard(
        "crates/economy-herds-upkeep/src/upkeep/tests/daily_schedule_and_shearing.rs",
        "economy.core",
        ("assets/game/economy.toml",),
    ),
    Guard(
        "crates/economy-herds-upkeep/src/upkeep/tests/level_schedule_and_allocation.rs",
        "economy.core",
        ("assets/game/economy.toml",),
    ),
    Guard(
        "crates/economy-herds-upkeep/src/upkeep/tests/oracle_parity.rs",
        "economy.core",
        ("assets/game/economy.toml",),
    ),
    # CK-445: budget tests exercise the shipped near-tier rules.
    Guard("crates/economy-market/src/budget.rs", "economy.core", ("assets/game/economy.toml",)),
    Guard(
        "crates/economy-market/src/budget/tests.rs", "economy.core", ("assets/game/economy.toml",)
    ),
    Guard(
        "crates/economy-market/src/budget/tests/routing.rs",
        "economy.core",
        ("assets/game/economy.toml",),
    ),
    Guard(
        "crates/economy-market/src/budget/tests/funding.rs",
        "economy.core",
        ("assets/game/economy.toml",),
    ),
    # CK-398: fuel ordering tests read the shipped economy rules.
    Guard("crates/economy-consumption/src/fuel.rs", "economy.core", ("assets/game/economy.toml",)),
    # CK-404: the start-by-need tests check the shipped fuel-rate and method data.
    Guard(
        "crates/economy-opening/src/start_levels_tests.rs",
        "economy.core",
        ("assets/game/economy.toml",),
    ),
    Guard(
        "crates/economy-opening/src/start_levels_tests/demand.rs",
        "economy.core",
        ("assets/game/economy.toml",),
    ),
    Guard(
        "crates/economy-opening/src/start_levels_tests/allocation.rs",
        "economy.core",
        ("assets/game/economy.toml",),
    ),
    Guard(
        "crates/economy-opening/src/start_levels_tests/authored_rules.rs",
        "economy.core",
        ("assets/game/economy.toml",),
    ),
    # CK-660: the tests of food work by need check the shipped foods and methods.
    Guard(
        "crates/economy-opening/src/start_levels/need_tests.rs",
        "economy.core",
        ("assets/game/economy.toml",),
    ),
    # CK-391: the swap's tests load the shipped rules, whose two new numbers (the market capacity of a building level and the
    # swap's loss limit) they read, and run the exchange over them.
    Guard(
        "crates/economy-market/src/swap_tests/positions.rs",
        "economy.core",
        ("assets/game/economy.toml",),
    ),
    Guard(
        "crates/economy-market/src/swap_tests/allowance.rs",
        "economy.core",
        ("assets/game/economy.toml",),
    ),
    Guard(
        "crates/economy-market/src/swap_tests/herds.rs",
        "economy.core",
        ("assets/game/economy.toml",),
    ),
    # CK-433: the shared fixtures (moved out of the swap's tests) load the shipped rules, whose two new numbers (the market
    # capacity of a building level and the swap's loss limit) the swap's tests read, and run the exchange over them.
    Guard(
        "crates/economy/src/fixtures.rs",
        "economy.core",
        ("assets/game/economy.toml",),
    ),
    # CK-561: register each trade test topic that directly reads shipped game inputs.
    Guard(
        "crates/economy-trade/src/trade_tests/death_plans.rs",
        "economy.core",
        ("assets/game/causes.toml", "assets/game/diseases.toml"),
    ),
    Guard(
        "crates/economy-trade/src/trade_tests/disease_disability.rs",
        "economy.core",
        ("assets/game/diseases.toml",),
    ),
    Guard(
        "crates/economy-trade/src/trade_tests/disease_imports.rs",
        "economy.core",
        ("assets/game/diseases.toml",),
    ),
    Guard(
        "crates/economy-trade/src/trade_tests/disease_onsets.rs",
        "economy.core",
        ("assets/game/diseases.toml",),
    ),
    # CK-921: the trade tests that run hiring alone are with hiring, and read the same causes of death.
    *(
        Guard(
            f"crates/economy-hiring/src/movement_tests/{topic}.rs",
            "economy.core",
            ("assets/game/causes.toml",),
        )
        for topic in ("death_plans", "hourly_world")
    ),
    # CK-917: the trade cases that run whole days, with the rigs that they share with `ck-economy-trade` by path.
    *(
        Guard(
            f"crates/economy-world/tests/trade_daily/{topic}.rs",
            "economy.core",
            (read,),
        )
        for topic, read in (
            ("crew_attendance", "assets/game/economy.toml"),
            ("eight_markets", "crates/economy-trade/src/choose/tests/market_rig.rs"),
            ("expedition_leave", "crates/economy-trade/src/expedition_tests/clock.rs"),
            ("hourly_world", "assets/game/causes.toml"),
            ("save_validation", "assets/game/economy.toml"),
        )
    ),
    Guard(
        "crates/economy-world/tests/trade_daily/main.rs",
        "economy.core",
        (
            "crates/economy-trade/src/choose_tests/table.rs",
            "crates/economy-trade/src/trade_tests/orders.rs",
        ),
    ),
    # CK-391: the game-boundary witness of the swap loads the same shipped rules and runs the game's own noon step.
    Guard(
        "apps/codekarl/src/game/tests/trade_swap.rs",
        "rust.app",
        ("assets/game/economy.toml",),
    ),
    Guard(
        "apps/codekarl/src/readout_tests.rs",
        "rust.app",
        ("assets/ui/font/", "scripts/ui/main.lua"),
    ),
    Guard(
        "apps/codekarl/src/readout_tests/standin_refusals.rs",
        "rust.app",
        ("assets/ui/font/",),
    ),
    Guard(
        "apps/codekarl/src/vm.rs",
        "rust.app",
        ("scripts/gameplay/main.lua",),
    ),
    # The startup font without a scenario (CK-208) loads the shipped font in its tests, and the startup theme (CK-216) the shipped theme.
    Guard(
        "apps/codekarl/src/lib.rs",
        "rust.app",
        ("assets/ui/font/font.toml", "assets/ui/theme.toml"),
    ),
    # The theme's tests (CK-216) check the shipped theme and its art, and run the art scripts' `--check`.
    Guard("apps/codekarl/src/theme.rs", "rust.app", ("assets/ui/",)),
    # The widget library's tests (CK-208, CK-210) run the shipped library over the shipped font and button textures.
    Guard(
        "apps/codekarl/src/ui_link/widget_witness_tests.rs",
        "rust.app",
        ("assets/ui/", "scripts/ui/"),
    ),
    Guard(
        "apps/codekarl/src/ui_link/group_tests.rs",
        "rust.app",
        ("assets/ui/", "scripts/ui/"),
    ),
    Guard(
        "apps/codekarl/src/ui_link/group_tests/real_ui_and_tooltips.rs",
        "rust.app",
        ("assets/ui/", "scripts/ui/"),
    ),
    Guard(
        "apps/codekarl/src/ui_link/group_tests/chrome_and_focus.rs",
        "rust.app",
        ("assets/ui/", "scripts/ui/"),
    ),
    # CK-212: the lists' tests run the shipped UI over the shipped font and art; `game.places` reads Ireland 768's locations.
    Guard(
        "apps/codekarl/src/ui_link/list_tests.rs",
        "rust.app",
        ("assets/ui/", "scripts/ui/"),
    ),
    Guard(
        "apps/codekarl/src/ui_link/list_tests/tints_bars_and_selection.rs",
        "rust.app",
        ("assets/ui/", "scripts/ui/"),
    ),
    Guard(
        "apps/codekarl/src/ui_link/list_tests/witness_and_hotspots.rs",
        "rust.app",
        ("assets/ui/", "scripts/ui/"),
    ),
    # CK-295: the list bar's tests run the shipped library over the shipped font and art.
    Guard(
        "apps/codekarl/src/ui_link/listbar_tests.rs",
        "rust.app",
        ("assets/ui/", "scripts/ui/"),
    ),
    # CK-306: the number field's tests run the shipped number field, typing, window and pointer libraries over the shipped font and theme.
    Guard(
        "apps/codekarl/src/ui_link/numberfield_tests.rs",
        "rust.app",
        ("assets/ui/", "scripts/ui/"),
    ),
    # CK-303: the text field's tests run the shipped text field, number field, typing, window and pointer libraries over the shipped font and theme.
    Guard(
        "apps/codekarl/src/ui_link/textfield_tests.rs",
        "rust.app",
        ("assets/ui/", "scripts/ui/"),
    ),
    # CK-299: the scroll bar's tests run the shipped list, card stack and bar libraries over the shipped font and art.
    Guard(
        "apps/codekarl/src/ui_link/scrollbar_tests.rs",
        "rust.app",
        ("assets/ui/", "scripts/ui/"),
    ),
    Guard(
        "apps/codekarl/src/ui_link/settings_graphics_tests.rs",
        "rust.app",
        ("assets/ui/", "scripts/ui/"),
    ),
    # CK-314: the typing function's tests run the shipped typing and window libraries over the shipped font and art.
    Guard(
        "apps/codekarl/src/ui_link/typing_tests.rs",
        "rust.app",
        ("assets/ui/", "scripts/ui/"),
    ),
    # CK-297: the pause menu's tests run the shipped menu, window and button libraries over the shipped font and theme.
    Guard(
        "apps/codekarl/src/ui_link/menu_tests.rs",
        "rust.app",
        ("assets/ui/", "scripts/ui/"),
    ),
    # CK-300: the glossary reader's tests run the shipped reader, list, tooltip and menu libraries over the shipped glossary, font and theme.
    Guard(
        "apps/codekarl/src/ui_link/glossary_reader_tests.rs",
        "rust.app",
        ("assets/ui/", "scripts/ui/"),
    ),
    # CK-305: the save / load screen's tests run the shipped screen, menu, window, card stack, text field and list bar libraries over the
    # shipped font and theme, with the game's save calls answered by a stand-in or by a real core over a temporary saves directory.
    Guard(
        "apps/codekarl/src/ui_link/save_screen_tests.rs",
        "rust.app",
        ("assets/ui/", "scripts/ui/"),
    ),
    Guard("apps/codekarl/src/game_api.rs", "rust.app", ("assets/scenarios/ireland-768/",)),
    Guard("apps/codekarl/src/go_to.rs", "rust.app", ("assets/scenarios/ireland-768/",)),
    # CK-235: the map controller's rule-table test loads Ireland's shipped map and checks the lane accepts its grids.
    Guard(
        "apps/codekarl/src/map_app/tests/projection_and_rivers.rs",
        "rust.app",
        ("assets/map/ireland/",),
    ),
    # The places list's window witness (CK-212) runs the shipped UI script over Ireland 768 with the shipped assets.
    Guard(
        "apps/codekarl/tests/support/places_list.rs",
        "rust.app",
        ("scripts/ui/main.lua", "assets/"),
    ),
    # The time bar's window support (CK-209) reads the shipped UI script, and stages the shipped theme and its art (CK-216).
    Guard(
        "apps/codekarl/tests/support/time_bar.rs",
        "rust.app",
        ("scripts/ui/main.lua", "assets/ui/"),
    ),
    Guard(
        "apps/codekarl/src/ui_link/expedition_tests.rs",
        "rust.app",
        ("scripts/ui/main.lua", "assets/ui/"),
    ),
    # These off-screen GPU cases decode the same shipped font as part of their owning crate tests.
    Guard(
        "crates/gpu-metal/tests/presenter_instanced/cases.rs",
        "metal.window-instanced",
        ("assets/ui/font/",),
    ),
    Guard(
        "crates/gpu-vulkan/tests/gpu_scene/mod.rs",
        "vulkan.gpu",
        ("assets/ui/font/",),
    ),
    # Native and Rust test support compiled into another crate's test targets.
    Guard(
        "crates/gpu-vulkan/build.rs",
        "vulkan.window",
        ("crates/window-glfw/tests/native/testing.m", "crates/window-glfw/tests/native/testing.h"),
    ),
    Guard(
        "crates/gpu-vulkan/tests/support/mod.rs",  # includes the info binding by path
        "vulkan.window",
        ("crates/window-glfw/tests/support/",),
        after="CK-83",
    ),
    # The info binding's own check that no other file binds the native info function, which reads the test
    # directories of both crates (compiled into the GLFW and the Vulkan window tests).
    Guard(
        "crates/window-glfw/tests/support/info_abi.rs",
        "glfw.window",
        ("crates/window-glfw/tests/", "crates/gpu-vulkan/tests/"),
        unselected=(
            (
                "crates/gpu-vulkan/tests/",
                "also compiled into vulkan.window, which the crate's own directory selects",
            ),
        ),
        after="CK-83",
    ),
    Guard("crates/gpu-vulkan/tests/window.rs", "vulkan.window", (SUPERVISOR, ACTIVATION_WATCH)),
    Guard(
        "crates/gpu-metal/build.rs",
        "metal.window-core",
        ("crates/window-cocoa/tests/native/activation_watch.inc",),
    ),
    Guard("crates/gpu-metal/tests/presenter.rs", "metal.window-core", (ACTIVATION_WATCH,)),
    Guard("crates/render-2d/tests/metal_window.rs", "render2d.metal-window", (ACTIVATION_WATCH,)),
    Guard(
        "crates/render-2d/tests/scale.rs",
        "metal.scale",
        (ACTIVATION_WATCH,),
        unselected=(
            (ACTIVATION_WATCH, "metal.scale is optional and only runs when the owner schedules it"),
        ),
    ),
    Guard("crates/window-cocoa/tests/window_cocoa.rs", "native.window", (ACTIVATION_WATCH,)),
    # CK-159: `ck-render-2d`'s Vulkan window test compiles `ck-window-glfw`'s native filter (its build script) and includes the
    # info binding and the shared supervisor by path.
    Guard(
        "crates/render-2d/build.rs",
        "render2d.vulkan-window",
        ("crates/window-glfw/tests/native/testing.m", "crates/window-glfw/tests/native/testing.h"),
    ),
    Guard(
        "crates/render-2d/tests/vulkan_window.rs",
        "render2d.vulkan-window",
        (SUPERVISOR, "crates/window-glfw/tests/support/", ACTIVATION_WATCH),
    ),
    Guard(
        "crates/window-glfw/build.rs",
        "glfw.window",
        ("crates/window-cocoa/tests/native/activation_watch.inc",),
    ),
    Guard("crates/gpu-vulkan/tests/gpu.rs", "vulkan.gpu", (SUPERVISOR,)),
    Guard("crates/window-glfw/tests/window_glfw.rs", "glfw.window", (SUPERVISOR, ACTIVATION_WATCH)),
    # The application's tests and the shipped configuration, scripts and CLI spec.
    # CK-99: the Vulkan real-window case also draws the demonstration's image, and the headless case runs the quad
    # demonstration. Replacing the image is a file change that must not open a window by itself (`rust.app`
    # decodes the shipped image headless).
    Guard(
        "apps/codekarl/tests/vulkan_app.rs",
        "vulkan.app",
        (
            "config/demo-glfw-vulkan.toml",
            "config/demo-glfw-vulkan-decline.toml",
            "config/demo-glfw-vulkan-callback-error.toml",
            "config/demo-quad-vulkan.toml",
            # CK-159: the common demonstration it runs on `glfw-vulkan`, unchanged.
            "config/demo-scene.toml",
            ACTIVATION_WATCH,
            "scripts/ui/demo_scene.lua",
            "scripts/gameplay/main.lua",
            "assets/",
        ),
        unselected=(
            (
                "assets/",
                "the demonstration's image: the owner's own replaces it as a file change, which must not open a "
                "window by itself; `rust.app` decodes the shipped image headless",
            ),
            ("config/demo-scene.toml", DEMO_RULE),
            ("scripts/ui/demo_scene.lua", DEMO_RULE),
            ("scripts/gameplay/main.lua", DEMO_RULE),
        ),
    ),
    Guard(
        "apps/codekarl/tests/vulkan_app/harness.rs",
        "vulkan.app",
        ("assets/",),
        unselected=(
            (
                "assets/",
                "the demonstration's image: the owner's own replaces it as a file change, which must not open a "
                "window by itself; `rust.app` decodes the shipped image headless",
            ),
        ),
    ),
    Guard(
        "apps/codekarl/tests/vulkan_app/map_cases.rs",
        "vulkan.app",
        ("assets/",),
        unselected=(
            (
                "assets/",
                "the demonstration's image: the owner's own replaces it as a file change, which must not open a "
                "window by itself; `rust.app` decodes the shipped image headless",
            ),
        ),
    ),
    Guard(
        "apps/codekarl/tests/vulkan_app/runtime_cases.rs",
        "vulkan.app",
        (
            "config/demo-glfw-vulkan.toml",
            "config/demo-glfw-vulkan-decline.toml",
            "config/demo-glfw-vulkan-callback-error.toml",
            "config/demo-quad-vulkan.toml",
            "config/demo-scene.toml",
            "scripts/ui/demo_scene.lua",
            "scripts/gameplay/main.lua",
        ),
        unselected=(
            ("config/demo-scene.toml", DEMO_RULE),
            ("scripts/ui/demo_scene.lua", DEMO_RULE),
            ("scripts/gameplay/main.lua", DEMO_RULE),
        ),
    ),
    Guard(
        "apps/codekarl/tests/windowed.rs",
        "app.native-window",
        ("config/codekarl.toml", "scripts/ui/main.lua", "assets/", ACTIVATION_WATCH),
        unselected=(
            ("config/codekarl.toml", OWNER_RULE),
            (
                "assets/",
                "the demonstration's image: the owner's own replaces it as a file change, which must not open a "
                "window by itself; `rust.app` decodes the shipped image headless",
            ),
        ),
    ),
    # CK-162: the Vulkan Lua profile reads the same two shared modules; its group `vulkan.scale` is optional and never selected by a file change.
    Guard(
        "apps/codekarl/tests/vulkan_scale_lua.rs",
        "vulkan.scale",
        (
            "crates/render-2d/tests/scale/fixtures.rs",
            "crates/render-2d/tests/scale/layout.rs",
            ACTIVATION_WATCH,
        ),
        unselected=(
            (
                "crates/render-2d/tests/scale/fixtures.rs",
                "the Vulkan scale group is optional and owner-scheduled: no file change selects it, and the pure tests "
                "in `render2d.core` judge the fixtures",
            ),
            (
                "crates/render-2d/tests/scale/layout.rs",
                "the Vulkan scale group is optional and owner-scheduled: no file change selects it, and the pure tests "
                "in `render2d.core` judge the layout",
            ),
            (
                ACTIVATION_WATCH,
                "vulkan.scale is optional and only runs when the owner schedules it",
            ),
        ),
    ),
    # CK-162: the Vulkan scale harness's workers install the activation watch (CK-164) like the Metal harness's.
    Guard(
        "crates/render-2d/tests/vulkan_scale.rs",
        "vulkan.scale",
        (ACTIVATION_WATCH,),
        unselected=(
            (
                ACTIVATION_WATCH,
                "vulkan.scale is optional and only runs when the owner schedules it",
            ),
        ),
    ),
    # CK-130: the Lua profile of the scale acceptance writes the render-2d harness's fixtures with its layout. The optional
    # group `metal.scale` is never selected by a file change.
    Guard(
        "apps/codekarl/tests/scale_lua.rs",
        "metal.scale",
        (
            "crates/render-2d/tests/scale/fixtures.rs",
            "crates/render-2d/tests/scale/layout.rs",
            ACTIVATION_WATCH,
        ),
        unselected=(
            (
                "crates/render-2d/tests/scale/fixtures.rs",
                "the scale group is optional and owner-scheduled: no file change selects it, and the pure tests "
                "in `render2d.core` judge the layout",
            ),
            (
                "crates/render-2d/tests/scale/layout.rs",
                "the scale group is optional and owner-scheduled: no file change selects it, and the pure tests "
                "in `render2d.core` judge the layout",
            ),
            (ACTIVATION_WATCH, "metal.scale is optional and only runs when the owner schedules it"),
        ),
    ),
    Guard(
        "apps/codekarl/tests/lua_vms.rs",
        "rust.app",
        ("config/codekarl.toml", "scripts/ui/main.lua"),
    ),
    # CK-264: the shipped-game configuration test loads the config and verifies its referenced inputs and default binary.
    Guard(
        "apps/codekarl/src/config.rs",
        "rust.app",
        (
            "config/game.toml",
            "assets/scenarios/ireland-768/",
            "scripts/ui/main.lua",
            "scripts/gameplay/main.lua",
            "apps/codekarl/Cargo.toml",
        ),
    ),
    Guard(
        "apps/codekarl/src/settings/tests/theme_and_debug.rs",
        "rust.app",
        ("assets/ui/theme.toml", "scripts/ui/"),
    ),
    Guard("apps/codekarl/tests/cli_spec/support.rs", "rust.app", ("specs/bootstrap.json",)),
    # CK-93: the render API's headless tests run the shipped demonstration configuration and decode its image;
    # `rust.app` claims `config/`, `scripts/` and `assets/`.
    Guard(
        "apps/codekarl/tests/render.rs",
        "rust.app",
        (
            "config/demo-quad.toml",
            "config/demo-scene.toml",
            "scripts/ui/demo_scene.lua",
            "scripts/gameplay/main.lua",
            "assets/",
        ),
    ),
    # CK-126: the headless driver's cases run the shipped live-scene demonstration script over the shipped assets.
    Guard(
        "apps/codekarl/src/demo_tests.rs",
        "rust.app",
        ("scripts/ui/demo_scene.lua", "assets/"),
    ),
    # CK-93: the demonstration script over the fake native backend, and the real-window case with the
    # placeholder image. The shared configuration and scripts never select a native window group, and the
    # demonstration's own files belong to the window case that runs them (`native.window`).
    Guard(
        "apps/codekarl/src/windowed/render_tests.rs",
        "rust.app",
        ("scripts/ui/demo_quad.lua", "assets/"),
    ),
    # CK-93: the source guard reads the application's own sources and tests (no outside path).
    Guard(
        "apps/codekarl/tests/runtime.rs",
        "rust.app",
        # The headless save runs the binary on the map crate's fixture scenario with the repository's assets (CK-466).
        ("assets/", "crates/map/tests/network/scenarios/fixture/"),
    ),
    Guard("apps/codekarl/tests/source_guard.rs", "rust.app", APP_SOURCES),
    # CK-270: the application's glossary loader validates the shipped UI glossary against its font.
    Guard(
        "apps/codekarl/src/glossary.rs",
        "rust.app",
        ("assets/ui/glossary.toml",),
    ),
    # Guards that read only files their own group already claims (listed so the inventory is complete).
    Guard("apps/codekarl/src/vulkan/tests.rs", "rust.app", ("apps/codekarl/src/vulkan/real.rs",)),
    Guard(
        "crates/runtime/tests/no_waiting_log_calls.rs", "rust.core", ("crates/runtime/src/lib.rs",)
    ),
    Guard(
        "crates/window/tests/window/records.rs", "rust.core", ("crates/window/src/main_loop.rs",)
    ),
    Guard(
        "tests/test_rust_lints.py",
        "unittest-lints",
        (
            "apps/codekarl/src/main.rs",
            "crates/window-glfw/src/backend.rs",
            "crates/window-glfw/build.rs",
            "clippy.toml",
            "Cargo.toml",
        ),
    ),
    # The analyzer build of a copy of the workspace's Metal crate, with its real bridge source edited.
    Guard(
        "tests/test_check_tools.py",
        "unittest-bootstrap",
        ("crates/gpu-metal/native/bridge.m", "crates/gpu-metal/build.rs", *TOOLCHAIN_FILES),
    ),
    Guard(
        "tests/test_bootstrap.py",
        "unittest-bootstrap",
        ("rust-toolchain.toml",),
    ),
    Guard(
        "tests/test_cli_retired.py",
        "unittest-lease",
        ("rust-toolchain.toml",),
        unselected=(("rust-toolchain.toml", FIXTURE_COPY),),
    ),
    Guard(
        "tests/test_rollout.py",
        "unittest-lease",
        ("rust-toolchain.toml",),
        unselected=(("rust-toolchain.toml", FIXTURE_COPY),),
    ),
    # The real-toolchain lease test builds and checks a copy of the whole workspace as its workload; a failure
    # there is the floor's clippy or doc, or `rust.core`, which any Rust edit selects anyway.
    # CK-86: the search-hiding rules and Pijul's ignore file, listed by name in the test (so the idiom scan
    # does not see them); AGENTS.md is a Python path.
    Guard(
        "tests/test_rgignore.py",
        "unittest-check",
        (
            ".rgignore",
            ".ignore",
            "AGENTS.md",
            # The real-ripgrep search runs over this tree and requires these files of it.
            "docs/",
            "docs/vision.md",
            "docs/guide/CURSOR.md",
            "docs/archive/",
        ),
    ),
    Guard(
        "tests/check_fix.py",
        "unittest-check",
        (
            "Cargo.toml",
            "Cargo.lock",
            "clippy.toml",
            "rust-toolchain.toml",
            ".ignore",
            "specs/bootstrap.json",
            "assets/game/weather.toml",
        ),
        unselected=(
            (
                "specs/bootstrap.json",
                "workload copy: the floor and rust.core fail on its own changes",
            ),
        ),
    ),
    Guard(
        "tests/test_check.py",
        "unittest-check",
        ("crates/",),
        unselected=(
            (
                "crates/",
                "scans on-disk crates/economy* manifests directly while unittest-catalog owns crates/",
            ),
        ),
    ),
    Guard(
        "tests/test_check_steps.py",
        "unittest-check",
        ("clippy.toml",),
    ),
    Guard(
        "tests/test_check_env.py",
        "unittest-check",
        ("assets/game/weather.toml",),
    ),
)

GUARDS: tuple[Guard, ...] = (*GUARDS_CORE, *GUARDS_SIM, *GUARDS_APP)
