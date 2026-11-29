// Dynamic mode: removed 1.x attributes are props on universal elements.
export const a = (
  <div>
    <Comp>
      <view classList={{ a: true }} use:x on:click={() => {}} />
    </Comp>
  </div>
);
