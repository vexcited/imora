const COLORS = ["#d5b9f8", "#c6a0f6", "#ab73f2", "#8a4fd8", "#ffc94d", "#ff8fb1"];

type Burst = {
  amount: number;
  /** how far pieces fly sideways and up, in multiples of 200px. */
  x: [number, number];
  y: [number, number];
  size: number;
  duration: number;
  delay?: [number, number];
  fall: string;
};

const between = ([min, max]: [number, number]) => min + Math.random() * (max - min);

/** throws confetti out of `host`, the pieces remove themselves once they landed. */
export const confetti = (host: HTMLElement, burst: Burst) => {
  if (matchMedia("(prefers-reduced-motion: reduce)").matches) return;
  for (let index = 0; index < burst.amount; index++) {
    const piece = document.createElement("span");
    const round = index % 2 === 0;
    piece.style.cssText = `position:absolute;left:0;top:0;margin:-${burst.size / 2}px;pointer-events:none;width:${burst.size}px;height:${round ? burst.size : burst.size * 0.45}px;border-radius:${round ? "50%" : "1px"};background:${COLORS[index % COLORS.length]}`;
    host.append(piece);
    const x = between(burst.x) * 200;
    const y = -between(burst.y) * 200;
    const spin = between([-720, 720]);
    piece
      .animate(
        [
          { transform: "translate(0, 0) rotate(0deg)", opacity: 1 },
          { transform: `translate(${x}px, ${y}px) rotate(${spin / 3}deg)`, opacity: 1, offset: 0.25 },
          { transform: `translate(${x * 1.15}px, calc(${y}px + ${burst.fall})) rotate(${spin}deg)`, opacity: 0 },
        ],
        {
          duration: burst.duration * between([0.8, 1.2]),
          delay: burst.delay ? between(burst.delay) : 0,
          easing: "cubic-bezier(0.2, 0.6, 0.4, 1)",
          fill: "backwards",
        },
      )
      .finished.then(
        () => piece.remove(),
        () => piece.remove(),
      );
  }
};
