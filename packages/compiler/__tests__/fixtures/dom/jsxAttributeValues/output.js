import { template as _$template } from "r-dom";
import { insert as _$insert } from "r-dom";
import { createComponent as _$createComponent } from "r-dom";
import { spread as _$spread } from "r-dom";
import { ref as _$ref } from "r-dom";
import { effect as _$effect } from "r-dom";
import { setAttribute as _$setAttribute } from "r-dom";
import { delegateEvents as _$delegateEvents } from "r-dom";
var _tmpl$ = /* @__PURE__ */ _$template(`<div>after`);
var _tmpl$2 = /* @__PURE__ */ _$template(`<span>static`);
var _tmpl$3 = /* @__PURE__ */ _$template(`<span>`);
var _tmpl$4 = /* @__PURE__ */ _$template(`<div>`);
var _tmpl$5 = /* @__PURE__ */ _$template(`<label>`);
var _tmpl$6 = /* @__PURE__ */ _$template(`<button>go`);
var _tmpl$7 = /* @__PURE__ */ _$template(`<div>content`);
var _tmpl$8 = /* @__PURE__ */ _$template(`<span>own`);
var _tmpl$9 = /* @__PURE__ */ _$template(`<h1>fallback`);
var _el$ = _tmpl$();
_$setAttribute(_el$, "data", _tmpl$2());
const staticValue = _el$;
var _el$3 = _tmpl$();
_$effect(() => (() => {
	var _el$4 = _tmpl$3();
	_$insert(_el$4, () => {
		return state.value;
	});
	return _el$4;
})(), (_v$) => {
	_$setAttribute(_el$3, "data", _v$);
});
const dynamicValue = _el$3;
var _el$5 = _tmpl$4();
_$effect((() => state.compute()), (_v$) => {
	_$setAttribute(_el$5, "data", _v$);
});
const iifeValue = _el$5;
var _el$6 = _tmpl$4();
_$effect(() => {
	return {
		e: (() => {
			var _el$7 = _tmpl$3();
			_$insert(_el$7, () => {
				return state.first;
			});
			return _el$7;
		})(),
		t: (() => {
			var _el$8 = _tmpl$5();
			_$insert(_el$8, () => {
				return state.second;
			});
			return _el$8;
		})()
	};
}, ({ e, t }, _p$) => {
	e !== _p$?.e && _$setAttribute(_el$6, "first", e);
	t !== _p$?.t && _$setAttribute(_el$6, "second", t);
});
const multiValues = _el$6;
var _el$9 = _tmpl$6();
_el$9._$$click = () => mount(_tmpl$7());
const handlerValue = _el$9;
var _el$11 = _tmpl$4();
_$ref(() => {
	return (el) => el.appendChild(_tmpl$8());
}, _el$11);
const refValue = _el$11;
var _el$13 = _tmpl$4();
_$spread(_el$13, [props, { get data() {
	var _el$14 = _tmpl$3();
	_$insert(_el$14, () => {
		return state.value;
	});
	return _el$14;
} }], false);
const spreadValue = _el$13;
var _el$15 = _tmpl$4();
_$insert(_el$15, _$createComponent(Comp, { get fallback() {
	return _tmpl$9();
} }));
const propValue = _el$15;
_$delegateEvents(["click"]);
