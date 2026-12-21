import json
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch, Mock
from zipfile import ZipFile

from tools import federation_11r_run as runner


class Run11RTests(unittest.TestCase):
    def setup_paths(self, temporary):
        base=Path(temporary)
        return base,base/"evidence",base,base

    @patch.object(runner,"validate",return_value={"grid":"2x2","seats":120})
    @patch.object(runner.subprocess,"run",return_value=Mock(stdout="test-head\n"))
    @patch.object(runner,"resolve_binary")
    @patch.object(runner,"run_logged")
    def test_build_failure_archives_log_no_benchmark(self,run,resolve,_git,_validate):
        with tempfile.TemporaryDirectory() as tmp:
            root,out,fixture,retail=self.setup_paths(tmp)
            def mocked(cmd,path,root):
                path.write_text(path.name,encoding="utf-8")
                return 7 if path.name=="build.log" else 0
            run.side_effect=mocked
            self.assertEqual(runner.execute(root,out,fixture,retail,"0,1,2,3,4,5,6,7",9000,300),7)
            self.assertEqual(run.call_count,3)
            resolve.assert_not_called()
            with ZipFile(str(out)+".zip") as z:
                self.assertIn("evidence/build.log",z.namelist())
                self.assertEqual(json.loads(z.read("evidence/handoff.json"))["stage"],"build")

    @patch.object(runner,"validate",return_value={"grid":"2x2","seats":120})
    @patch.object(runner.subprocess,"run",return_value=Mock(stdout="test-head\n"))
    @patch.object(runner,"resolve_binary")
    @patch.object(runner,"run_logged")
    def test_release_binary_and_result_archive(self,run,resolve,_git,_validate):
        with tempfile.TemporaryDirectory() as tmp:
            root,out,fixture,retail=self.setup_paths(tmp)
            exe=root/"real-owned-release.exe"
            resolve.return_value=exe,"release"
            def mocked(cmd,path,root):
                path.write_text(path.name,encoding="utf-8")
                if path.name=="performance.log":
                    self.assertIn(str(exe),cmd)
                    self.assertIn("9000",cmd)
                    self.assertIn("0,1,2,3,4,5,6,7",cmd)
                    (out/"performance").mkdir()
                    (out/"performance"/"summary.json").write_text("{}",encoding="utf-8")
                return 0
            run.side_effect=mocked
            self.assertEqual(runner.execute(root,out,fixture,retail,"0,1,2,3,4,5,6,7",9000,300),0)
            resolve.assert_called_once_with(root,"vera20k-federation","release")
            with ZipFile(str(out)+".zip") as z:
                self.assertIn("evidence/performance/summary.json",z.namelist())
                self.assertEqual(json.loads(z.read("evidence/handoff.json"))["stage"],"completed")

    @patch.object(runner,"validate",return_value={"grid":"2x2","seats":120})
    @patch.object(runner,"run_logged")
    def test_dry_run_and_no_overwrite(self,run,_validate):
        with tempfile.TemporaryDirectory() as tmp:
            root,out,fixture,retail=self.setup_paths(tmp)
            runner.execute(root,out,fixture,retail,"0,1,2,3,4,5,6,7",9000,300,True)
            run.assert_not_called()
            self.assertFalse(out.exists())
            Path(str(out)+".zip").touch()
            with self.assertRaises(ValueError):
                runner.execute(root,out,fixture,retail,"0,1,2,3,4,5,6,7",9000,300)
