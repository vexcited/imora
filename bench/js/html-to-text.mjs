// html-to-text 9.0.5 as gallery calls it, `@react-email/render`'s `toPlainText`.
import { readFileSync } from 'node:fs';
import { toPlainText } from '@react-email/render';
import { bench } from './harness.mjs';

const root = new URL('../../', import.meta.url);
const email = readFileSync(new URL('bench/fixtures/email-album-invite.html', root), 'utf8');
const cases = JSON.parse(readFileSync(new URL('crates/imora-html-to-text/tests/html_to_text.json', root), 'utf8'));
const documents = cases.filter((c) => typeof c.text === 'string').map((c) => c.html);

bench('imora-html-to-text', 'album invite email (8.5 KB)', () => toPlainText(email));
bench('imora-html-to-text', `${documents.length} parity documents`, () => {
  let n = 0;
  for (const d of documents) n += toPlainText(d).length;
  return n;
});
