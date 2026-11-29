// Class properties: universal walks every value at the field (inventory §1 item 2).
import { store } from "./s";

export class Fields {
  element = <view />;
  setup = <view>{store.a}</view>;
  arrow = () => <view />;
  arrowSetup = () => <view>{store.a}</view>;
  arrowValue = () => store.ok && <view />;
  block = () => {
    return <view>{store.b}</view>;
  };
  component = () => <Comp />;
}
