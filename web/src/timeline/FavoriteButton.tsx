import { Show } from "solid-js";
import IconHeart from "~icons/tabler/heart";
import IconHeartMinus from "~icons/tabler/heart-minus";

import { toast } from "../components/Toast";
import { assetCount } from "../trash";
import { assets } from "../viewer/api";
import type { TimelineAsset } from "./api";

const allFavorite = (selected: TimelineAsset[]) => selected.length > 0 && selected.every((asset) => asset.isFavorite);

/** `FavoriteAction`: favorites are per user, so any selection becomes favorites unless it already all is. */
export const toggleFavorites = async (selected: TimelineAsset[]) => {
  const isFavorite = !allFavorite(selected);
  const ids = selected.filter((asset) => asset.isFavorite !== isFavorite).map((asset) => asset.id);
  try {
    // the server takes up to 1000 ids at once.
    for (let start = 0; start < ids.length; start += 1000)
      await assets.favorite(ids.slice(start, start + 1000), isFavorite);
    toast(`${isFavorite ? "Added" : "Removed"} ${assetCount(ids.length)} ${isFavorite ? "to" : "from"} favorites`);
    return true;
  } catch (error) {
    toast(`Unable to ${isFavorite ? "add to" : "remove from"} favorites: ${(error as Error).message}`);
    return false;
  }
};

/** the selection bar's favorite button, `onDone` runs once the favorites changed. */
export default function FavoriteButton(props: { selected: TimelineAsset[]; onDone: () => void }) {
  return (
    <button
      class="btn-quiet"
      title="Favorite (f)"
      onClick={async () => {
        if (await toggleFavorites(props.selected)) props.onDone();
      }}
    >
      <Show when={allFavorite(props.selected)} fallback={<IconHeart class="size-4.5" />}>
        <IconHeartMinus class="size-4.5" />
      </Show>
      <span class="hidden sm:inline">{allFavorite(props.selected) ? "Unfavorite" : "Favorite"}</span>
    </button>
  );
}
