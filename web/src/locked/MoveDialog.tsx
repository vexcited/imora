import ConfirmDialog from "../components/ConfirmDialog";
import { toast } from "../components/Toast";
import { assets } from "../viewer/api";

export type Move = { ids: string[]; unlock: boolean };

/** gallery's set visibility action, moves photos into or out of the locked folder once confirmed. */
export default function MoveDialog(props: { move?: Move; onClose: () => void; onMoved: (move: Move) => void }) {
  const unlock = () => props.move?.unlock ?? false;

  const run = async () => {
    const move = props.move;
    if (!move) return;
    try {
      await assets.setVisibility(move.ids, move.unlock ? "timeline" : "locked");
      const count = `${move.ids.length} ${move.ids.length === 1 ? "item" : "items"}`;
      toast(move.unlock ? `Moved ${count} out of the locked folder` : `Moved ${count} to the locked folder`);
      props.onClose();
      props.onMoved(move);
    } catch (error) {
      toast((error as Error).message);
    }
  };

  return (
    <ConfirmDialog
      open={!!props.move}
      title={unlock() ? "Remove from locked folder" : "Move to locked folder"}
      confirm="Move"
      danger={unlock()}
      onConfirm={run}
      onClose={props.onClose}
    >
      {unlock()
        ? "Are you sure you want to move these photos and videos out of the locked folder? They will be visible in your library."
        : "These photos and videos will be removed from all albums, and only viewable from the locked folder."}
    </ConfirmDialog>
  );
}
