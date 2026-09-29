// gallery's `EmailRepository.renderEmail`: the html, then the plain text, from the same element.
import { render } from '@react-email/render';
import { createElement } from 'react';
import { AlbumInviteEmail } from 'src/emails/album-invite.email.js';

export async function renderAlbumInvite(data: Record<string, string>, customTemplate?: string) {
  const component = createElement(AlbumInviteEmail, { ...(data as any), customTemplate });
  const html = await render(component, { pretty: false });
  const text = await render(component, { plainText: true });
  return { html, text };
}
