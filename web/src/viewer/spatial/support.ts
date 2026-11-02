let webgl2: boolean | undefined;

export const supportsWebGL2 = () => {
  if (webgl2 === void 0) {
    try {
      webgl2 = !!document.createElement("canvas").getContext("webgl2");
    } catch {
      webgl2 = false;
    }
  }
  return webgl2;
};

type OrientationWithPermission = typeof DeviceOrientationEvent & {
  requestPermission?: () => Promise<"granted" | "denied">;
};

/** iOS Safari only reports device tilt after a permission prompt, which has to come from a tap. */
export const requestTilt = () => {
  if (typeof DeviceOrientationEvent === "undefined") return;
  // once denied, the pointer and the idle sway still move the scene.
  (DeviceOrientationEvent as OrientationWithPermission).requestPermission?.().catch(() => void 0);
};
