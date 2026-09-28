// custom templates and data values for the email oracle, written to email-cases.json.
import { readFileSync, writeFileSync } from "node:fs";
const base = { baseUrl: "https://photos.example.com" };
const datas = {
  "test": [{ ...base, displayName: "Ada" }, { ...base, displayName: "Zoë & <co> \"q\" 'x'" }],
  "welcome": [
    { ...base, displayName: "Ada Lovelace", username: "ada@example.com", password: "s3cr&t<>" },
    { ...base, displayName: "Bob", username: "bob@example.com" },
    { ...base, displayName: "中文 😀", username: "u", password: "" },
  ],
  "album-invite": [
    { ...base, albumId: "0b5c", albumName: "Trip & <friends>", senderName: "Ada", recipientName: "Bob" },
    { ...base, albumId: "0b5c", albumName: "Été", senderName: "Zoë", recipientName: "Ünal", cid: "album-thumbnail" },
  ],
  "album-update": [
    { ...base, albumId: "1", albumName: "Summer 2026", recipientName: "Bob" },
    { ...base, albumId: "1", albumName: "x\"y'z", recipientName: "B & B", cid: "album-thumbnail" },
  ],
};
const stress = JSON.parse(readFileSync(new URL("./cases.json", import.meta.url), "utf8"));
const customs = [
  "",
  "Hello {displayName}, welcome!",
  "Plain text only\nwith newlines\n\nand paragraphs {username}",
  "<p>Hi {displayName},</p><p>Welcome to <b>Noodle</b>! Your username is <code>{username}</code> and password <i>{password}</i>.</p><p><a href=\"{baseUrl}\">{baseUrl}</a></p>",
  "<h1>Album {albumName}</h1><p>{senderName} shared an album with {recipientName}.</p><ul><li>Open <a href=\"{baseUrl}/albums/{albumId}\">the album</a></li><li>Enjoy</li></ul>",
  "<div style=\"padding: 10px\"><table width=\"100%\"><tr><td><p>Row 1</p></td></tr><tr><td><p>Row 2</p></td></tr></table></div>",
  "<table data-text-format=\"dataTable\"><tr><th>Album</th><th>Owner</th></tr><tr><td>{albumName}</td><td>{senderName}</td></tr></table>",
  "<p>unclosed <b>bold <i>both</p><div>after &amp; &copy &notit; &#x1F600;</div>",
  "<ol type=\"I\" start=\"4\"><li>four</li><li>five</li></ol><blockquote>quoted<br>text</blockquote><hr><pre>  keep   spaces\n  here</pre>",
  "<a href=\"mailto:{username}\">{username}</a> <a href=\"#top\">top</a> <img src=\"x.png\" alt=\"logo\"> <span data-skip-in-text=\"true\">hidden</span>",
  "{missing} {displayName} {} {{displayName}} {albumName",
  "<script>alert(1)</script><style>p{}</style><!-- note --><h3>Heading</h3>text",
  "<body><p>nested body</p></body>",
  ...stress.slice(300, 330),
];
writeFileSync(new URL("./email-cases.json", import.meta.url), JSON.stringify({ customs, datas }));
console.log(customs.length);
