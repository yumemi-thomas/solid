// A fragment class arrow capturing `this`: legacy never declares the capture.
export class K { d = () => <>{this.y}</>; }
