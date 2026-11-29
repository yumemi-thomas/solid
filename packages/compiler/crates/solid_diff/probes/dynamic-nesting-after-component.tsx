// Dynamic mode: errors come in lowering order, a component child's before the next child's.
export const a = (
  <view>
    <Comp>
      <div>
        <mesh />
      </div>
    </Comp>
    <span />
  </view>
);
