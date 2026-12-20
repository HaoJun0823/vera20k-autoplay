import configparser
from pathlib import Path
import unittest
from tools.federation_native_client import spawn_ini, server_command, client_environment


class NativeClientTests(unittest.TestCase):
    def test_bootstrap_30_seats_and_no_reserved_color(self):
        cfg = configparser.ConfigParser()
        cfg.read_string(spawn_ini(24301))
        self.assertEqual(cfg["Settings"].getint("AIPlayers"),29)
        self.assertEqual(cfg["Settings"].getint("PlayerCount"),1)
        self.assertEqual(cfg["Settings"].getint("Seed"),24301)
        expected = {f"multi{i}" for i in range(2,31)}
        for section in ("HouseColors","HouseCountries","HouseHandicaps"):
            self.assertEqual(set(cfg[section]),expected)
        colors = [int(v) for v in cfg["HouseColors"].values()]
        self.assertEqual(len(set(colors)),29)
        self.assertNotIn(8,colors)

    def test_commands_opt_in_and_keep_all_owners(self):
        maps=[Path(f"region-{i}.map") for i in range(4)]
        cmd=server_command(Path("server"),Path("retail"),Path("native"),maps,
                           dict(grid="2x2",tile_size=256),9000,24301,3)
        self.assertIn("--native-view",cmd)
        self.assertIn("--joint-observe",cmd)
        self.assertEqual(cmd[cmd.index("--instances")+1],"4")
        self.assertEqual(cmd.count("--map"),4)
        for path in maps:
            self.assertIn(str(path),cmd)

    def test_local_file_and_isolated_profile(self):
        env=client_environment(Path("retail"),Path("profile"),Path("native"))
        self.assertEqual(env["VERA20K_FEDERATION_VIEW_FILE"],str(Path("native/native-view.bin")))
        self.assertEqual(env["VERA20K_SETTINGS_DIR"],"profile")
        self.assertEqual(env["VERA20K_GAME_DIR"],"retail")
