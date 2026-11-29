// Dynamic mode: elements routed between the DOM renderer and the universal one (inventory §8).
import { store } from "./s";

export const universal = <view title={store.title}>{store.a}</view>;
export const dom = <div class="x">{store.a}</div>;
export const domInComponent = <Comp><div onClick={() => store.go()} /></Comp>;
export const universalInComponent = (
  <div>
    <Comp>
      <view />
    </Comp>
  </div>
);
export const fragment = (
  <>
    <div />
    <view />
  </>
);
