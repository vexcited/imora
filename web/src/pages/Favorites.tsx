import LibraryPage from "../timeline/LibraryPage";

// gallery's favorites page timeline.
export default function Favorites() {
  return (
    <LibraryPage
      title="Favorites"
      base="/favorites"
      locating
      options={() => ({
        isFavorite: true,
        withStacked: true,
        withPartners: true,
        withSharedSpaces: true,
        visibility: "timeline",
      })}
      heading={(total) => (
        <div class="px-3 pb-2 pt-6 sm:px-7">
          <h1 class="display text-3xl">Favorites</h1>
          <p class="mt-1 text-[15px] muted">
            {total() === undefined ? "" : `${total()!.toLocaleString()} ${total() === 1 ? "item" : "items"}`}
          </p>
        </div>
      )}
    />
  );
}
