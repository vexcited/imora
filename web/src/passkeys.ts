import { query } from "@solidjs/router";

import { api, type LoginResponse } from "./api";

export type Passkey = {
  id: string;
  name: string | null;
  createdAt: string;
  updatedAt: string;
  usedAt: string | null;
};

type PublicConfig = { passkey?: { enabled: boolean } };

export const getPublicConfig = query(() => api<PublicConfig>("GET", "/public/config"), "public-config");

/** `browserSupportsWebAuthn`. */
export const supportsPasskeys = () => typeof window !== "undefined" && typeof window.PublicKeyCredential === "function";

/** the browser closed its prompt: the user cancelled or no passkey matched. */
export const isCancelled = (error: unknown) => error instanceof Error && error.name === "NotAllowedError";

const toBase64url = (buffer: ArrayBuffer) => {
  let text = "";
  for (const byte of new Uint8Array(buffer)) text += String.fromCharCode(byte);
  return btoa(text).replaceAll("+", "-").replaceAll("/", "_").replace(/=+$/, "");
};

const fromBase64url = (value: string) => {
  const base64 = value.replaceAll("-", "+").replaceAll("_", "/");
  const text = atob(base64.padEnd(Math.ceil(base64.length / 4) * 4, "="));
  return Uint8Array.from(text, (char) => char.charCodeAt(0)).buffer;
};

type Descriptor = { id: string; type: "public-key"; transports?: string[] };

const descriptor = (credential: Descriptor) => ({
  ...credential,
  id: fromBase64url(credential.id),
  transports: credential.transports as AuthenticatorTransport[] | undefined,
});

// what `@simplewebauthn/browser` sends: the credential with its buffers as base64url.
const register = async (options: Record<string, any>) => {
  const credential = (await navigator.credentials.create({
    publicKey: {
      ...options,
      challenge: fromBase64url(options.challenge),
      user: { ...options.user, id: fromBase64url(options.user.id) },
      excludeCredentials: options.excludeCredentials?.map(descriptor),
    } as PublicKeyCredentialCreationOptions,
  })) as PublicKeyCredential | null;
  if (!credential) throw new Error("Registration was not completed");
  const response = credential.response as AuthenticatorAttestationResponse;
  const publicKey = response.getPublicKey?.();
  return {
    id: credential.id,
    rawId: toBase64url(credential.rawId),
    response: {
      attestationObject: toBase64url(response.attestationObject),
      clientDataJSON: toBase64url(response.clientDataJSON),
      transports: response.getTransports?.(),
      publicKeyAlgorithm: response.getPublicKeyAlgorithm?.(),
      publicKey: publicKey ? toBase64url(publicKey) : void 0,
      authenticatorData: response.getAuthenticatorData ? toBase64url(response.getAuthenticatorData()) : void 0,
    },
    type: credential.type,
    clientExtensionResults: credential.getClientExtensionResults(),
    authenticatorAttachment: credential.authenticatorAttachment ?? void 0,
  };
};

const authenticate = async (options: Record<string, any>) => {
  const credential = (await navigator.credentials.get({
    publicKey: {
      ...options,
      challenge: fromBase64url(options.challenge),
      allowCredentials: options.allowCredentials?.length ? options.allowCredentials.map(descriptor) : void 0,
    } as PublicKeyCredentialRequestOptions,
  })) as PublicKeyCredential | null;
  if (!credential) throw new Error("Authentication was not completed");
  const response = credential.response as AuthenticatorAssertionResponse;
  return {
    id: credential.id,
    rawId: toBase64url(credential.rawId),
    response: {
      authenticatorData: toBase64url(response.authenticatorData),
      clientDataJSON: toBase64url(response.clientDataJSON),
      signature: toBase64url(response.signature),
      userHandle: response.userHandle ? toBase64url(response.userHandle) : void 0,
    },
    type: credential.type,
    clientExtensionResults: credential.getClientExtensionResults(),
    authenticatorAttachment: credential.authenticatorAttachment ?? void 0,
  };
};

export const passkeys = {
  list: () => api<Passkey[]>("GET", "/passkeys"),
  rename: (id: string, name: string | null) => api<Passkey>("PATCH", `/passkeys/${id}`, { name }),
  remove: (id: string) => api<void>("DELETE", `/passkeys/${id}`),
  /** creates a passkey on this device for the signed in user. */
  create: async () => {
    const options = await api<Record<string, any>>("POST", "/passkeys/registration/start");
    return api<Passkey>("POST", "/passkeys/registration/finish", { response: await register(options) });
  },
  /** signs in with a passkey the browser offers. */
  login: async () => {
    const options = await api<Record<string, any>>("POST", "/passkeys/authentication/start");
    return api<LoginResponse>("POST", "/passkeys/authentication/finish", { response: await authenticate(options) });
  },
};
