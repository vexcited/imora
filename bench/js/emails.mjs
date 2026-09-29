// gallery's `EmailRepository.renderEmail` over its react templates, bundled from
// `bench/js/gallery` with `bun build gallery/render.ts --target=node --packages=external`.
import { readFileSync } from 'node:fs';
import { renderAlbumInvite } from './gallery/render.mjs';
import { benchAsync } from './harness.mjs';

const data = JSON.parse(readFileSync(new URL('../fixtures/email-album-invite.json', import.meta.url), 'utf8'));
await benchAsync('imora-emails', 'album invite, html and text', () => renderAlbumInvite(data));
const custom = '<p>Hi {recipientName}, {senderName} shared <b>{albumName}</b> with you.</p>';
await benchAsync('imora-emails', 'album invite with a custom template', () => renderAlbumInvite(data, custom));
