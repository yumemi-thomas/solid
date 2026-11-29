// Component and fragment children are their own roots: an earlier sibling's fragment, a spread
// element, and the component's later child.
declare const Comp: any, props: any, x: boolean;
export const a = (
  <Comp>
    <div {...props}>ok</div>
    <>
      <span>fine</span>
    </>
    <section>
      <div {...props} on:input={x} />
    </section>
  </Comp>
);
