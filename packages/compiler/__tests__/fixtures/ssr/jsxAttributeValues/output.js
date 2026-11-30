import { escape as _$escape } from "r-server";
import { ssr as _$ssr } from "r-server";
import { ssrAttribute as _$ssrAttribute } from "r-server";
import { ssrGroup as _$ssrGroup } from "r-server";
import { ssrElement as _$ssrElement } from "r-server";
var _tmpl$ = ["<div", ">after</div>"];
var _tmpl$2 = "<span>static</span>";
var _tmpl$3 = ["<span>", "</span>"];
var _tmpl$4 = ["<div", "></div>"];
var _tmpl$5 = [
	"<div",
	"",
	"></div>"
];
var _tmpl$6 = ["<label>", "</label>"];
var _tmpl$7 = "<button>go</button>";
var _tmpl$8 = "<div></div>";
var _tmpl$9 = "<span>own</span>";
var _tmpl$10 = ["<div>", "</div>"];
var _tmpl$11 = "<h1>fallback</h1>";
var _v$ = () => {
	return _$ssrAttribute("data", _tmpl$2);
};
const staticValue = _$ssr(_tmpl$, _v$);
var _v$2 = () => {
	var _v$3;
	return _$ssrAttribute("data", (_v$3 = () => {
		return _$escape(state.value);
	}, _$ssr(_tmpl$3, _v$3)));
};
const dynamicValue = _$ssr(_tmpl$, _v$2);
var _v$4 = () => {
	return _$ssrAttribute("data", (() => _$escape(state.compute(), true))());
};
const iifeValue = _$ssr(_tmpl$4, _v$4);
var _g$ = _$ssrGroup(() => {
	var _v$7, _v$8;
	return [_$ssrAttribute("first", (_v$7 = () => {
		return _$escape(state.first);
	}, _$ssr(_tmpl$3, _v$7))), _$ssrAttribute("second", (_v$8 = () => {
		return _$escape(state.second);
	}, _$ssr(_tmpl$6, _v$8)))];
}, 2);
const multiValues = _$ssr(_tmpl$5, _g$, _g$);
const handlerValue = _$ssr(_tmpl$7);
var _ref$ = (el) => el.appendChild(_$ssr(_tmpl$9));
const refValue = _$ssr(_tmpl$8);
const spreadValue = _$ssrElement("div", [props, { get data() {
	var _v$9 = () => {
		return _$escape(state.value);
	};
	return _$ssr(_tmpl$3, _v$9);
} }], undefined, false);
var _v$10 = _$escape(Comp({ get fallback() {
	return _$ssr(_tmpl$11);
} }));
const propValue = _$ssr(_tmpl$10, _v$10);
