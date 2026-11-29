// Dynamic mode: the DOM root checks its subtree for removed attributes before its children.
export const a = (
  <div>
    <view />
    <span classList={{ a: true }} />
  </div>
);
