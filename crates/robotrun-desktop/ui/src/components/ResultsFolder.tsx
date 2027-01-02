// Where the runs of the open test suite are kept: each run gets a folder of
// its own there, with its output.xml, log.html and report.html.
import { FolderOpen, RotateCcw } from "lucide-react";
import { command, pickPath, useStore } from "../store";
import { TextField } from "./settings/controls";

const set = (dir: string | null) => command({ kind: "setResultsDir", dir });

export function ResultsFolder(props: { label: string; describedBy?: string }) {
  const folder = useStore((s) => s.s?.history.folder);
  const canPick = useStore((s) => s.canPick);
  if (!folder) return null;
  const browse = async () => {
    const picked = await pickPath(true, "Choose the folder for the results of your runs", folder.dir);
    if (picked) set(picked);
  };
  return (
    <div className="results-folder">
      <TextField
        {...props}
        mono
        value={folder.setting ?? folder.dir}
        onCommit={(value) => set(value.trim() || null)}
      />
      {canPick && (
        <button className="btn sm" onClick={browse}>
          <FolderOpen size={13} /> Browse…
        </button>
      )}
      {folder.setting !== null && (
        <button className="btn sm ghost" title="Back to the folder of the configuration" onClick={() => set(null)}>
          <RotateCcw size={13} /> Use default
        </button>
      )}
      {folder.setting !== null && folder.setting !== folder.dir && (
        <div className="hint mono" title={folder.dir}>
          {folder.dir}
        </div>
      )}
    </div>
  );
}
