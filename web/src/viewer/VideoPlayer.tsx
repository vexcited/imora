import { createEffect, createMemo, onCleanup } from "solid-js";
import type { JSX } from "@solidjs/web";
import { getFeatures } from "../queries";
import type { ShareAuth } from "../sharing/api";
import { hlsSessionUrl, hlsUrl, playbackUrl, shareParams } from "./api";

type Props = Omit<JSX.VideoHTMLAttributes<HTMLVideoElement>, "src"> & {
  assetId: string;
  share?: ShareAuth;
  /** the plain file, for clips like live photo motion that never stream. */
  direct?: boolean;
};

const SESSION = /\/video\/stream\/([0-9a-f-]{36})\//;

/**
 * a video that streams through gallery's real time transcoding when the server offers it, like
 * gallery's player: hls.js where media source extensions exist, native hls on safari, and the
 * transcoded file otherwise. the server side session is released when the video changes or goes away.
 */
export default function VideoPlayer(props: Props) {
  let element!: HTMLVideoElement;
  const features = createMemo(() => getFeatures());

  createEffect(
    () => ({ id: props.assetId, share: props.share, stream: !props.direct && !!features()?.realtimeTranscoding }),
    ({ id, share, stream }) => {
      let session: string | undefined;
      let hls: import("hls.js").default | undefined;
      let disposed = false;
      const release = () => {
        if (!session) return;
        void fetch(hlsSessionUrl(id, session, share), { method: "DELETE" }).catch(() => {});
        session = undefined;
      };

      if (!stream) {
        element.src = playbackUrl(id, share);
      } else {
        void import("hls.js").then(({ default: Hls }) => {
          if (disposed) return;
          if (!Hls.isSupported()) {
            // safari plays hls natively, the session then lives until the server sweeps it.
            element.src = hlsUrl(id, share);
            return;
          }
          const params = shareParams(share);
          let rebuilds = 0;
          const start = (resume?: number) => {
            hls?.destroy();
            hls = new Hls({
              maxBufferLength: 30,
              maxMaxBufferLength: 60,
              maxBufferHole: 0.5,
              useMediaCapabilities: false,
              fragLoadPolicy: {
                default: {
                  maxTimeToFirstByteMs: 30_000,
                  maxLoadTimeMs: 60_000,
                  timeoutRetry: { maxNumRetry: 5, retryDelayMs: 100, maxRetryDelayMs: 0 },
                  errorRetry: { maxNumRetry: 3, retryDelayMs: 1000, maxRetryDelayMs: 8000 },
                },
              },
              xhrSetup: (xhr, url) => {
                const authenticated = new URL(url, location.origin);
                for (const [key, value] of params) authenticated.searchParams.set(key, value);
                xhr.open("GET", authenticated.href);
              },
            });
            const api = hls;
            api.on(Hls.Events.MANIFEST_PARSED, () => {
              session = api.levels[0]?.url[0]?.match(SESSION)?.[1];
            });
            api.on(Hls.Events.FRAG_LOADED, () => (rebuilds = 0));
            api.on(Hls.Events.ERROR, (_, data) => {
              // a 404 on a segment can mean the session expired, a new playlist opens another once.
              if (
                !data.fatal ||
                data.details !== Hls.ErrorDetails.FRAG_LOAD_ERROR ||
                data.response?.code !== 404 ||
                rebuilds++ >= 1
              ) {
                return;
              }
              session = undefined;
              start(element.currentTime);
            });
            api.loadSource(hlsUrl(id, share));
            api.attachMedia(element);
            if (resume !== undefined) api.once(Hls.Events.MANIFEST_PARSED, () => api.startLoad(resume));
          };
          start();
        });
      }

      const leave = () => release();
      addEventListener("pagehide", leave);
      return () => {
        disposed = true;
        removeEventListener("pagehide", leave);
        release();
        hls?.destroy();
        element.removeAttribute("src");
        element.load();
      };
    },
  );
  onCleanup(() => element?.pause());

  const { assetId: _, share: __, direct: ___, ...rest } = props;
  return <video ref={element} {...rest} />;
}
