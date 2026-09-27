import LibraryPage from "../timeline/LibraryPage";

// the same options gallery's photos page sends.
export default function Photos() {
  return (
    <LibraryPage
      title="Photos"
      base="/photos"
      options={(userId) => ({
        userId,
        visibility: "timeline",
        withStacked: true,
        withPartners: true,
        withSharedSpaces: true,
      })}
    />
  );
}
