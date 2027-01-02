"""Guard inventory entries: hook-isolation, catalog, map-tool, app-early and core economy guards."""

from catalog_fix import (
    APP_SOURCES,
    OWNER_RULE,
    TOOLCHAIN_FILES,
    Guard,
)

GUARDS_CORE: tuple[Guard, ...] = (
    # The hook-isolation guards: each scans the application's sources and tests and its own crate.
    Guard(
        "crates/gpu-metal/tests/hook_isolation.rs",
        "metal.isolation",
        (*APP_SOURCES, "crates/gpu-metal/native/", "crates/gpu-metal/Cargo.toml"),
    ),
    Guard(
        "crates/gpu-vulkan/tests/hook_isolation.rs",
        "vulkan.isolation",
        (*APP_SOURCES, "crates/gpu-vulkan/src/", "crates/gpu-vulkan/Cargo.toml"),
    ),
    # The catalog tests: the GLFW crate (sources and every file), the case-set declarations, the manifests
    # and the test directories `cargo metadata` derives the units from.
    Guard(
        "tests/catalog_fix.py",
        "unittest-catalog",
        ("crates/gpu-metal/tests/presenter.rs",),
    ),
    Guard(
        "tests/test_check_catalog.py",
        "unittest-catalog",
        (
            "crates/gpu-metal/tests/presenter.rs",
            "apps/codekarl/tests/cli_spec/support.rs",
            "apps/codekarl/tests/windowed.rs",
        ),
    ),
    Guard(
        "tests/test_check_catalog_crates.py",
        "unittest-catalog",
        (
            "crates/window-glfw/",
            "crates/log/src/lib.rs",
            "apps/codekarl/src/main.rs",
            *TOOLCHAIN_FILES[:2],
            "apps/codekarl/Cargo.toml",
            "crates/log/Cargo.toml",
            "crates/window/tests/",
            "crates/gpu-vulkan/tests/",
        ),
    ),
    Guard(
        "tests/test_check_catalog_metal_and_scale.py",
        "unittest-catalog",
        (
            "crates/gpu-metal/tests/",
            "apps/codekarl/src/economy_soak.rs",
            "apps/codekarl/src/game/setup.rs",
            "apps/codekarl/src/game/tests/switch_run.rs",
        ),
    ),
    Guard(
        "tests/test_check_catalog_vulkan_and_app.py",
        "unittest-catalog",
        (
            "apps/codekarl/tests/vulkan_app.rs",
            "apps/codekarl/tests/vulkan_app/",
            "apps/codekarl/tests/windowed.rs",
            "apps/codekarl/Cargo.toml",
            "crates/gpu-vulkan/tests/",
        ),
    ),
    Guard(
        "tests/test_check_catalog_guards.py",
        "unittest-catalog",
        ("crates/window-glfw/",),
    ),
    Guard(
        "tests/test_check_catalog_cli.py",
        "unittest-catalog",
        ("crates/gpu-vulkan/build.rs",),
    ),
    # CK-351: the retained stdlib drainage contract imports the production map helper and guards its caller.
    Guard(
        "tests/test_map_drainage.py",
        "unittest-map",
        (
            "assets/map/ireland/drainage.py",
            "assets/map/ireland/apply_edits.py",
            "assets/map/ireland/edits.toml",
            "assets/map/ireland/map.toml",
        ),
    ),
    Guard(
        "tests/test_map_weather.py",
        "unittest-map",
        (
            "assets/map/ireland/",
            "assets/map/backdrop/",
            "assets/game/weather.toml",
            "tools/generate_weather.py",
        ),
    ),
    Guard("tests/test_map_materials.py", "unittest-map", ("assets/map/ireland/",)),
    Guard(
        "tests/test_map_backdrop.py",
        "unittest-map",
        (
            "assets/map/backdrop/",
            "assets/map/ireland/",
            "assets/scenarios/ireland-768/locations.toml",
            "crates/map/tests/fixtures/",
        ),
    ),
    Guard("crates/map/tests/backdrop.rs", "map.core", ("assets/map/backdrop/",)),
    Guard("crates/sim/src/weather.rs", "sim.core", ("assets/game/weather.toml",)),
    Guard(
        "apps/codekarl/src/game/wind.rs",
        "rust.app",
        ("assets/map/backdrop/", "assets/game/weather.toml"),
    ),
    Guard(
        "apps/codekarl/src/game/wind/tests/steering_and_lows.rs",
        "rust.app",
        ("assets/map/backdrop/", "assets/game/weather.toml"),
    ),
    Guard(
        "apps/codekarl/src/game/wind/tests/worked_examples.rs",
        "rust.app",
        ("assets/map/backdrop/", "assets/game/weather.toml"),
    ),
    Guard(
        "apps/codekarl/src/game/wind/tests/steady_and_belt.rs",
        "rust.app",
        ("assets/map/backdrop/", "assets/game/weather.toml", "crates/map/tests/fixtures/backdrop/"),
    ),
    Guard(
        "apps/codekarl/src/game/weather_trial.rs",
        "rust.app",
        ("assets/map/backdrop/", "assets/game/weather.toml"),
    ),
    Guard("crates/sim/src/travel/tests/arithmetic.rs", "sim.core", ("assets/game/travel.toml",)),
    Guard("crates/sim/src/travel/tests/graph.rs", "sim.core", ("assets/game/travel.toml",)),
    Guard(
        "crates/sim/src/tide.rs",
        "sim.core",
        ("assets/game/travel.toml", "assets/game/weather.toml"),
    ),
    # CK-105: the renderer's re-export test checks its window fixture against the resource component's copy.
    Guard(
        "crates/render-2d/src/tests/resources.rs",
        "render2d.core",
        ("crates/resources/tests/fixtures/rgba8.png",),
    ),
    # CK-181: the shipped data of Ireland's map, which the `ck-map` validation test loads.
    Guard(
        "crates/map/tests/ireland.rs",
        "map.core",
        ("assets/map/ireland/", "assets/scenarios/ireland-768/"),
    ),
    # CK-358: the location-kind and catchment unit tests load the shipped scenario.
    Guard(
        "crates/map/src/scenario/tests/ireland_and_weather.rs",
        "map.core",
        ("assets/scenarios/ireland-768/",),
    ),
    # CK-389: the land-network unit test walks the shipped Ireland graph.
    Guard("crates/map/src/network.rs", "map.core", ("assets/scenarios/ireland-768/",)),
    # CK-348: the water import tool's tests load `import_waters.py` from the map directory by its path: plain Python, no other tool.
    Guard("tests/map_waters_fix.py", "unittest-waters", ("assets/map/ireland/import_waters.py",)),
    Guard("tests/map_network_fix.py", "unittest-network", ("assets/map/ireland/network.py",)),
    Guard(
        "tests/test_map_network.py",
        "unittest-network",
        ("assets/map/ireland/", "assets/scenarios/ireland-768/"),
    ),
    Guard(
        "tests/test_map_network_storage.py",
        "unittest-network",
        ("assets/map/ireland/", "assets/scenarios/ireland-768/"),
    ),
    Guard(
        "tests/test_map_network_ireland.py",
        "unittest-network",
        ("assets/map/ireland/", "assets/scenarios/ireland-768/", "crates/map/tests/network/"),
    ),
    Guard(
        "tests/test_map_network_crossings.py",
        "unittest-network",
        ("assets/scenarios/ireland-768/", "crates/map/tests/network/"),
    ),
    Guard(
        "tests/test_map_network_water.py",
        "unittest-network",
        ("crates/map/tests/network/",),
    ),
    Guard(
        "tests/test_map_network_ireland_water.py",
        "unittest-network",
        ("assets/map/ireland/", "assets/scenarios/ireland-768/"),
    ),
    Guard(
        "tests/test_map_network_rust_water.py",
        "unittest-network",
        (
            # CK-401: it makes again the stored world and the layer that the loader's water tests read.
            "crates/map/src/water_tests.rs",
            "crates/map/tests/water/",
        ),
    ),
    # The application tests that read shipped files or hash workspace inputs belong to rust.app.
    Guard(
        "apps/codekarl/src/game/travel/itinerary.rs",
        "rust.app",
        ("assets/game/travel.toml", "assets/scenarios/ireland-768/"),
    ),
    Guard(
        "apps/codekarl/src/game/travel/tests/fixtures_and_water.rs",
        "rust.app",
        ("assets/game/travel.toml", "assets/scenarios/ireland-768/", "crates/map/tests/network/"),
    ),
    Guard(
        "apps/codekarl/src/game/travel/tests/ireland_and_precision.rs",
        "rust.app",
        ("assets/game/travel.toml", "assets/scenarios/ireland-768/", "crates/map/tests/network/"),
    ),
    # CK-432: the expedition route's tests time its legs against the shipped network's own itineraries.
    Guard(
        "apps/codekarl/src/game/expedition_route/tests.rs",
        "rust.app",
        ("assets/game/travel.toml", "assets/scenarios/ireland-768/"),
    ),
    # CK-435: the map readback fixture loads the vehicle rules; the art witness hashes the shipped chips.
    Guard("apps/codekarl/src/game/expedition_map.rs", "rust.app", ("assets/game/economy.toml",)),
    Guard("apps/codekarl/src/expedition_art_tests.rs", "rust.app", ("assets/ui/expeditions/",)),
    # CK-433: the trade network's tests (the reverse search against forward searches, the searches shared for an hour, the clipped ways)
    # read the shipped travel rules and Ireland's network.
    Guard(
        "apps/codekarl/src/game/trade_ways.rs",
        "rust.app",
        ("assets/game/travel.toml", "assets/scenarios/ireland-768/"),
    ),
    # CK-478: the route store's tests read the shipped travel rules, Ireland's network and the map crate's fixture network.
    Guard(
        "apps/codekarl/src/game/trade_ways_store_tests.rs",
        "rust.app",
        ("assets/game/travel.toml", "assets/scenarios/ireland-768/", "crates/map/tests/network/"),
    ),
    # CK-489: the cut's cases on a way with a crossing read the shipped travel rules, Ireland's network and the map crate's fixture network.
    Guard(
        "apps/codekarl/src/game/expedition_route_crossing_tests.rs",
        "rust.app",
        ("assets/game/travel.toml", "assets/scenarios/ireland-768/", "crates/map/tests/network/"),
    ),
    # CK-494: the whole-number trimmer's tests read the shipped travel rules, Ireland's network and the map crate's fixture network.
    Guard(
        "apps/codekarl/src/game/expedition_route/whole_clip.rs",
        "rust.app",
        ("assets/game/travel.toml", "crates/map/tests/network/scenarios/fixture"),
    ),
    Guard(
        "apps/codekarl/src/game/expedition_route_whole_tests.rs",
        "rust.app",
        (
            "assets/game/travel.toml",
            "assets/scenarios/ireland-768/",
            "crates/map/tests/network/",
            # The ways the two clippers make at a boundary, which the economy's meal and tide tests read.
            "crates/economy/src/clipped_boundary_ways.txt",
        ),
    ),
    # CK-478: the game-owned routes' tests (the opening works the game's routes; a load builds them again) read the shipped travel rules and
    # Ireland's network.
    Guard(
        "apps/codekarl/src/game/setup_trade_tests.rs",
        "rust.app",
        ("assets/game/travel.toml", "assets/scenarios/ireland-768/"),
    ),
    # CK-490: the archive failure witness loads the shipped character rules.
    Guard(
        "apps/codekarl/src/game/setup_archive_cache_tests.rs",
        "rust.app",
        ("assets/game/economy.toml",),
    ),
    Guard(
        "apps/codekarl/tests/travel_scale.rs",
        "travel.scale",
        ("assets/game/travel.toml", "assets/scenarios/ireland-768/"),
    ),
    Guard("apps/codekarl/src/font/tests.rs", "rust.app", ("assets/ui/font/",)),
    Guard(
        "apps/codekarl/src/font/tests/validation_and_art.rs",
        "rust.app",
        ("assets/ui/font/",),
    ),
    # CK-335: the debug layer's headless rendering tests load the shipped font.
    Guard("apps/codekarl/src/debug_layer.rs", "rust.app", ("assets/ui/font/",)),
    Guard(
        "apps/codekarl/src/game/tests/gameplay_runtime.rs",
        "rust.app",
        ("scripts/gameplay/main.lua", "assets/game/economy.toml"),
    ),
    # CK-227 (the base lacked these rows, since its planned selection did not include `unittest-catalog`): the soak reads Ireland 768
    # by default, the economy view's tests load the shipped rules and Ireland's start, the UI link's Ireland test loads its scenario,
    # and the location panel's tests run the shipped UI script.
    Guard(
        "apps/codekarl/src/economy_soak.rs",
        "rust.app",
        ("assets/scenarios/ireland-768/", "assets/game/economy.toml"),
    ),
    Guard("apps/codekarl/src/game/view.rs", "rust.app", ("assets/",)),
    Guard("apps/codekarl/src/ui_link.rs", "rust.app", ("assets/", "scripts/ui/main.lua")),
    # CK-231 (the same gap): the map modes' tests load Ireland 768's map and places, and their window witness runs the shipped UI script.
    Guard("apps/codekarl/src/map_modes.rs", "rust.app", ("assets/scenarios/ireland-768/",)),
    # CK-244 / CK-409 / CK-492: setup's split test modules load the shipped Ireland scenario, rules, weather and network fixture.
    Guard(
        "apps/codekarl/src/game/setup/island_neighbour_tests.rs",
        "rust.app",
        ("assets/scenarios/ireland-768/",),
    ),
    Guard(
        "apps/codekarl/src/game/setup/nearby_place_tests.rs",
        "rust.app",
        ("assets/scenarios/ireland-768/",),
    ),
    Guard(
        "apps/codekarl/src/game/setup/neighbour_land_tests.rs",
        "rust.app",
        ("assets/scenarios/ireland-768/",),
    ),
    Guard(
        "apps/codekarl/src/game/setup/switch_replay_tests.rs",
        "rust.app",
        ("assets/game/economy.toml",),
    ),
    Guard(
        "apps/codekarl/src/game/setup/stretch_save_tests/mod.rs",
        "rust.app",
        ("assets/", "crates/map/tests/network/"),
    ),
    Guard(
        "apps/codekarl/src/game/setup/stretch_save_tests/history_recovery_tests.rs",
        "rust.app",
        ("assets/scenarios/ireland-768/",),
    ),
    Guard(
        "apps/codekarl/src/game/setup/stretch_save_tests/opening_and_payday_tests.rs",
        "rust.app",
        ("assets/",),
    ),
    Guard(
        "apps/codekarl/src/game/setup/stretch_save_tests/switching_tests.rs",
        "rust.app",
        ("assets/scenarios/ireland-768/", "assets/game/economy.toml"),
    ),
    Guard(
        "apps/codekarl/src/game/setup/stretch_save_tests/validation_tests.rs",
        "rust.app",
        ("assets/",),
    ),
    Guard(
        "apps/codekarl/src/game/setup/stretch_save_tests/weather_fuel_tests.rs",
        "rust.app",
        ("assets/",),
    ),
    # CK-647: the benchmark's 30-day comparison with the ordinary game runs the shipped Ireland scenario.
    Guard(
        "apps/codekarl/src/game/setup/bench/tests.rs",
        "rust.app",
        ("assets/scenarios/ireland-768/",),
    ),
    Guard("apps/codekarl/src/game/stretch.rs", "rust.app", ("crates/map/tests/network/",)),
    # CK-409: the ten-year run and the card test load the shipped rules and Ireland 768's start.
    Guard(
        "apps/codekarl/src/game/tests/switch_run.rs",
        "rust.app",
        ("assets/scenarios/ireland-768/", "assets/game/economy.toml"),
    ),
    # CK-277: tooltip widget tests read the shipped glossary for the date explanation contract.
    Guard("apps/codekarl/src/widget_tests.rs", "rust.app", ("assets/ui/glossary.toml",)),
    Guard(
        "apps/codekarl/src/ui_link/location_tests/cards.rs", "rust.app", ("assets/ui/location/",)
    ),
    # The shipped UI witness reads the shipped script, so the narrow app.ui-witness group owns that dependency.
    Guard(
        "apps/codekarl/tests/support/map_modes.rs",
        "app.native-window",
        ("scripts/ui/main.lua",),
        unselected=(("scripts/ui/main.lua", OWNER_RULE),),
    ),
    Guard(
        "apps/codekarl/src/ui_link/location_tests/mod.rs",
        "rust.app",
        ("assets/scenarios/ireland-768/", "assets/game/economy.toml", "scripts/ui/main.lua"),
    ),
    Guard(
        "apps/codekarl/src/ui_link/location_tests/tooltips.rs",
        "rust.app",
        ("scripts/ui/main.lua", "assets/ui/"),
    ),
    # CK-375: the character screen's tests check the icons and portraits it draws against the generators that write them.
    Guard(
        "apps/codekarl/src/ui_link/location_tests/characters.rs",
        "rust.app",
        ("assets/ui/",),
    ),
    Guard(
        "apps/codekarl/src/ui_link/location_tests/ledger.rs",
        "rust.app",
        ("assets/scenarios/ireland-768/", "assets/game/economy.toml"),
    ),
    # CK-464: the status panel uses a shipped opening; the culture profile test loads shipped rules.
    Guard(
        "apps/codekarl/src/ui_link/location_tests/character_pop.rs",
        "rust.app",
        ("assets/scenarios/ireland-768/", "assets/game/economy.toml"),
    ),
    # CK-476: the contracts display tests load the shipped opening and rules alongside real-view checks.
    Guard(
        "apps/codekarl/src/ui_link/location_tests/contracts.rs",
        "rust.app",
        ("assets/scenarios/ireland-768/", "assets/game/economy.toml"),
    ),
    Guard(
        "apps/codekarl/src/ui_link/location_tests/culture_window.rs",
        "rust.app",
        ("assets/game/economy.toml",),
    ),
    Guard(
        "apps/codekarl/src/ui_link/location_tests/panel_layout_refresh.rs",
        "rust.app",
        ("scripts/ui/main.lua",),
    ),
    Guard(
        "apps/codekarl/src/game/tests/mod.rs",
        "rust.app",
        ("assets/ui/font/font.toml", "assets/ui/theme.toml"),
    ),
    Guard(
        "apps/codekarl/src/game/tests/setup.rs",
        "rust.app",
        (
            "assets/game/weather.toml",
            "Cargo.lock",
            "rust-toolchain.toml",
            "crates/sim/Cargo.toml",
            "crates/lua/Cargo.toml",
            "crates/sim/src/",
            "crates/lua/src/",
            "apps/codekarl/src/game/",
            # CK-401: the shipped scenario starts and its network files are hashed.
            "assets/scenarios/ireland-768/",
        ),
    ),
    # CK-418: fixture and revision tests read the authored event log sample.
    Guard(
        "apps/codekarl/src/game/events.rs",
        "rust.app",
        ("config/event-log-fixture.toml",),
    ),
    Guard(
        "apps/codekarl/src/game/tests/core_behaviour.rs",
        "rust.app",
        ("config/event-log-fixture.toml",),
    ),
    # CK-225: the app's Ireland economy-start integration test reads the shared rules and scenario assets.
    Guard(
        "apps/codekarl/src/game/economy.rs",
        "rust.app",
        ("assets/game/economy.toml", "assets/scenarios/ireland-768/"),
    ),
    # CK-362: the character passes' scheduler tests load the shipped rules, which include the personality data.
    Guard(
        "apps/codekarl/src/game/tests/character_passes.rs",
        "rust.app",
        (
            "assets/game/economy.toml",
            "assets/game/personality.toml",
            "assets/game/events/character-events.toml",
            "assets/game/events/attributes-skills.toml",
        ),
    ),
    # CK-364: the life cycle's scheduler tests load the shipped rules (and with them the life-cycle files) and Ireland's start.
    Guard(
        "apps/codekarl/src/game/tests/life_cycle.rs",
        "rust.app",
        (
            "assets/game/economy.toml",
            "assets/game/lifecycle/life-cycle.toml",
            "assets/game/lifecycle/names.toml",
            "assets/game/lifecycle/epithets.toml",
            "assets/game/lifecycle/connections.toml",
            "assets/game/lifecycle/generator.toml",
            "assets/scenarios/ireland-768/",
        ),
    ),
    # CK-370: a new game of the shipped 768 scenario loads the shipped rules (with the life-cycle, generator and genetic files), the map and
    # the scenario with its real figures.
    Guard(
        "apps/codekarl/src/game/tests/start_768.rs",
        "rust.app",
        (
            "config/event-log-fixture.toml",
            "assets/game/",
            "assets/map/ireland/",
            "assets/scenarios/ireland-768/",
        ),
    ),
    # CK-588: shared shipped-economy test fixtures load the ordinary scenario and rules.
    Guard(
        "apps/codekarl/src/testing.rs",
        "rust.app",
        (
            "assets/game/",
            "assets/map/ireland/",
            "assets/scenarios/ireland-768/",
        ),
    ),
    # CK-587: Stage A uses the shipped economy, weather, characters and map.
    Guard(
        "apps/codekarl/src/game/tests/opening_stocks.rs",
        "rust.app",
        (
            "assets/game/",
            "assets/map/ireland/",
            "assets/scenarios/ireland-768/",
        ),
    ),
    Guard(
        "apps/codekarl/src/game/tests/ore_claims.rs",
        "rust.app",
        ("assets/game/economy.toml", "assets/scenarios/ireland-768/"),
    ),
    # CK-375: the character view's tests load the shipped rules and house names and read a new game of the shipped 768 scenario.
    Guard(
        "apps/codekarl/src/game/tests/character_view.rs",
        "rust.app",
        (
            "assets/game/",
            "assets/map/ireland/",
            "assets/scenarios/ireland-768/",
        ),
    ),
    # CK-370: the start's tests add an event of their own to the shipped character events.
    Guard(
        "crates/characters/tests/start/main.rs",
        "economy.core",
        ("assets/game/events/character-events.toml",),
    ),
    Guard(
        "crates/characters/tests/start/figures_ancestry.rs",
        "economy.core",
        ("assets/game/events/character-events.toml",),
    ),
    Guard(
        "crates/characters/tests/start/slots_households.rs",
        "economy.core",
        ("assets/game/events/character-events.toml",),
    ),
    Guard(
        "crates/characters/tests/start/clergy_relatives.rs",
        "economy.core",
        ("assets/game/events/character-events.toml",),
    ),
    Guard(
        "crates/characters/tests/start/burn_in.rs",
        "economy.core",
        ("assets/game/events/character-events.toml",),
    ),
    Guard(
        "crates/characters/tests/start/generated_deaths.rs",
        "economy.core",
        ("assets/game/events/character-events.toml",),
    ),
    # CK-370: the loader's tests read the shipped figure files.
    Guard(
        "crates/characters/tests/figures.rs",
        "economy.core",
        ("assets/scenarios/ireland-768/",),
    ),
    # The registry's shipped-data tests read the registry outside the economy crate.
    Guard("crates/economy/src/peoples.rs", "economy.core", ("assets/game/peoples.toml",)),
    # CK-493: the tide tests load a copy of the shipped game rules, with the travel and weather rules changed, as the game loads them.
    Guard("crates/economy-trade/src/tide_tests.rs", "economy.core", ("assets/game/",)),
    # CK-495: the cases of straw, brushwood, hewn timber and the wright's workshop load the shipped economy rules.
    Guard("crates/economy/src/building_materials_tests.rs", "economy.core", ("assets/game/",)),
    Guard(
        "crates/economy/src/building_materials_tests/wood_fuels.rs",
        "economy.core",
        ("assets/game/",),
    ),
    Guard(
        "crates/economy/src/building_materials_tests/workshops.rs",
        "economy.core",
        ("assets/game/",),
    ),
    Guard(
        "crates/economy/src/stone_iron_tests.rs",
        "economy.core",
        ("assets/game/economy.toml", "assets/scenarios/ireland-768/economy.toml"),
    ),
    Guard(
        "crates/economy-production/src/lower_tests/stone_iron_daily.rs",
        "economy.core",
        ("assets/game/economy.toml", "assets/scenarios/ireland-768/economy.toml"),
    ),
    # CK-475: the clientship opening-contract tests load the shipped game rules and Ireland-768 economy.
    Guard(
        "crates/economy/src/fixtures/clientship_world.rs",
        "economy.core",
        ("assets/game/economy.toml", "assets/scenarios/ireland-768/economy.toml"),
    ),
    Guard(
        "crates/economy-contracts/src/clientship_tests/obligations.rs",
        "economy.core",
        ("assets/game/economy.toml", "assets/scenarios/ireland-768/economy.toml"),
    ),
    Guard(
        "crates/economy-world/tests/daily_meals/clientship_hospitality.rs",
        "economy.core",
        ("assets/game/economy.toml", "assets/scenarios/ireland-768/economy.toml"),
    ),
    Guard(
        "crates/economy-hiring/src/lower_tests/harvest_labour.rs",
        "economy.core",
        ("assets/game/economy.toml", "assets/scenarios/ireland-768/economy.toml"),
    ),
    Guard(
        "crates/economy-opening/src/lib/tests/clientship.rs",
        "economy.core",
        ("assets/game/economy.toml", "assets/scenarios/ireland-768/economy.toml"),
    ),
    # CK-463: the arrival tests load the shipped economy rules.
    Guard("crates/economy/src/culture_arrival_tests.rs", "economy.core", ("assets/game/",)),
    Guard("crates/economy/src/lumber_camp_tests.rs", "economy.core", ("assets/game/",)),
    Guard(
        "crates/economy-opening/src/lumber_camp_tests/camp_opening.rs",
        "economy.core",
        ("assets/game/",),
    ),
    Guard(
        "crates/economy-world/tests/whole_day/camp_production.rs", "economy.core", ("assets/game/",)
    ),
    Guard("crates/economy/src/lumber_camp_tests/tool_inputs.rs", "economy.core", ("assets/game/",)),
    Guard("crates/economy-opening/src/fixtures/lumber_camps.rs", "economy.core", ("assets/game/",)),
    Guard("crates/economy/src/ore_claims.rs", "economy.core", ("assets/game/economy.toml",)),
    Guard("crates/economy/src/ore_claims/tests.rs", "economy.core", ("assets/game/economy.toml",)),
    Guard(
        "crates/economy/src/ore_claims/tests/claims.rs",
        "economy.core",
        ("assets/game/economy.toml",),
    ),
    # CK-471: security tests load the shipped economy rules.
    Guard(
        "crates/economy-contracts/src/security.rs", "economy.core", ("assets/game/economy.toml",)
    ),
    Guard(
        "crates/economy-contracts/src/security/tests.rs",
        "economy.core",
        ("assets/game/economy.toml",),
    ),
    Guard(
        "crates/economy-contracts/src/security/tests/support.rs",
        "economy.core",
        ("assets/game/economy.toml",),
    ),
    Guard(
        "crates/economy-contracts/src/security/tests/modifiers.rs",
        "economy.core",
        ("assets/game/economy.toml",),
    ),
    Guard(
        "crates/economy-contracts/src/security/tests/protection.rs",
        "economy.core",
        ("assets/game/economy.toml",),
    ),
    # CK-225/555: the crate-root tests and fixtures read these shipped inputs from their topic files.
    *(
        Guard(
            f"crates/economy/src/lib/tests/{topic}.rs",
            "economy.core",
            ("assets/game/economy.toml",),
        )
        for topic in (
            "clothing",
            "daily_food",
            "opening_jobs",
        )
    ),
    # CK-927: workshops, and their upkeep beside a second way to reckon it, start from the shipped rules.
    Guard(
        "crates/economy-production/src/lower_tests/stone_iron.rs",
        "economy.core",
        ("assets/game/economy.toml",),
    ),
    Guard(
        "crates/economy-world/tests/production_steps/upkeep_parity.rs",
        "economy.core",
        ("assets/game/economy.toml",),
    ),
    # CK-926: the orders for comforts of the homes start from the shipped rules.
    Guard(
        "crates/economy-consumption/src/lower_tests/comfort_orders.rs",
        "economy.core",
        ("assets/game/economy.toml",),
    ),
    Guard(
        "crates/economy-consumption/src/fixtures/boat_camp.rs",
        "economy.core",
        ("assets/game/economy.toml",),
    ),
    # CK-919: the orders for comforts are tested with the market, and start from the shipped rules.
    Guard(
        "crates/economy-market/src/lower_tests/comfort_orders.rs",
        "economy.core",
        ("assets/game/economy.toml",),
    ),
    *(
        Guard(
            f"crates/economy/src/fixtures/{topic}.rs",
            "economy.core",
            ("assets/game/economy.toml",),
        )
        for topic in (
            "building_materials",
            "fee_state",
            "home_fuel",
            "owner_order",
            "production",
            "supply_support",
            "synthetic",
        )
    ),
    # CK-914: the opening's own cases of iron and smithies start from the shipped rules and Ireland.
    *(
        Guard(
            f"crates/economy-opening/src/lib/tests/{topic}.rs",
            "economy.core",
            ("assets/game/economy.toml", "assets/scenarios/ireland-768/economy.toml"),
        )
        for topic in ("iron_start",)
    ),
    # CK-926: the smiths of an opening use up their first tools in a whole day.
    Guard(
        "crates/economy-world/tests/whole_day/smithy_start.rs",
        "economy.core",
        ("assets/game/economy.toml", "assets/scenarios/ireland-768/economy.toml"),
    ),
    # CK-917: the tests of the start of the economy that wait for a trip share the clock of the trip tests by path.
    Guard(
        "crates/economy-opening/src/lib.rs",
        "economy.core",
        ("crates/economy-trade/src/expedition_tests/clock.rs",),
    ),
    # CK-925: the monthly pause of a wright's workshop, and the comfort that a job takes off a home, start from the shipped rules.
    *(
        Guard(
            f"crates/economy-world/tests/{topic}.rs",
            "economy.core",
            ("assets/game/economy.toml",),
        )
        for topic in (
            "planner_pause",
            "seal_trade_cross/household_and_liquidation/fuel_comfort",
            "seal_trade_cross/market/funding",
        )
    ),
    # CK-915: the planner's tests of whole days share the builders and looks of its unit tests.
    Guard(
        "crates/economy-world/tests/switching_daily/daily.rs",
        "economy.core",
        (
            "crates/economy-switching/src/switching/tests/look_support.rs",
            "crates/economy-switching/src/switching/tests/march_support.rs",
        ),
    ),
    *(
        Guard(
            f"crates/economy-world/tests/whole_day/{topic}.rs",
            "economy.core",
            ("assets/game/economy.toml",),
        )
        for topic in ("herd_work", "production_staffing")
    ),
    Guard(
        "crates/economy-consumption/src/lower_tests/fuel_comfort.rs",
        "economy.core",
        ("assets/game/weather.toml",),
    ),
    Guard(
        "crates/economy/src/lib/tests/shipped_data.rs",
        "economy.core",
        (
            "assets/game/economy.toml",
            "assets/game/causes.toml",
            "assets/scenarios/ireland-768/economy.toml",
        ),
    ),
    Guard(
        "crates/economy/src/lib/tests/storage_opening.rs",
        "economy.core",
        ("assets/scenarios/ireland-768/economy.toml",),
    ),
    Guard(
        "crates/economy-world/tests/day_lib_a/clothing.rs",
        "economy.core",
        ("assets/game/economy.toml",),
    ),
    Guard(
        "crates/economy-world/tests/day_lib_a/fuel_comfort.rs",
        "economy.core",
        ("assets/game/economy.toml",),
    ),
    Guard(
        "crates/economy-world/tests/day_lib_a/shipped_data.rs",
        "economy.core",
        ("assets/game/economy.toml",),
    ),
    Guard(
        "crates/economy-world/tests/day_production/harvest.rs",
        "economy.core",
        ("assets/game/",),
    ),
    Guard(
        "crates/economy-world/tests/day_production/wood_fuels.rs",
        "economy.core",
        ("assets/game/",),
    ),
    Guard(
        "crates/economy-world/tests/day_production/workshops.rs",
        "economy.core",
        ("assets/game/",),
    ),
    Guard(
        "crates/economy-world/tests/day_production/tool_inputs.rs",
        "economy.core",
        ("assets/game/",),
    ),
    Guard(
        "crates/economy-world/tests/day_market_world/funding.rs",
        "economy.core",
        ("assets/game/economy.toml",),
    ),
    Guard(
        "crates/economy-world/tests/day_market_world/security_support.rs",
        "economy.core",
        ("assets/game/economy.toml",),
    ),
    Guard(
        "crates/economy-world/tests/day_lib_a/herd_pause_witness.rs",
        "methods.year",
        (
            "crates/economy/tests/herd_paused_daily.txt",
            "crates/economy/tests/herd_paused_starvation.txt",
        ),
    ),
    Guard(
        "crates/economy-world/tests/day_market_world/food_energy_ledger_holds_and_noon.rs",
        "economy.core",
        ("crates/economy-trade/src/expedition_tests/clock.rs",),
    ),
)
