// solid-fuzz seed 0x5eed, iteration 637 (shrunk): a <Show> callback that calls its parameter,
// with a `when` that is not a getter call, keeps the component (legacy lowered it to a ternary
// that reads `when` where the callback read `u()`). An intended difference:
// docs/simplification-batch-4.md, `<Show>` callbacks.
import{}from"";[]=e();export const a=<p><Show when={s}>{(u)=><b>{u()}</b>}</Show></p>
