// Dynamic mode: a component lowered under a DOM element is the DOM's (its dropped ref names
// nothing), one lowered elsewhere the universal transform's (it still names a `_ref$`).
import { store } from "./s";

export const universalContext = <Comp ref />;
export const domContext = (
  <div>
    <Comp ref />
  </div>
);
export const refs = (
  <section>
    <Comp ref={store.r} />
    <Outer>
      <view>
        <Comp ref={store.r} ref />
      </view>
      <Comp ref={store.q} />
    </Outer>
  </section>
);
export const fragments = (
  <div>
    <Comp>
      <>
        <span />
        <b />
      </>
    </Comp>
  </div>
);
