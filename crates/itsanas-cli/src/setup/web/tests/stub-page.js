// The least of a browser the page's own functions need, for `page_runs.rs`:
// elements by id, made when first asked for, and answers given by the test.
'use strict';

const byId = new Map();
const asked = [];
let answers = function () { return {}; };

function element(tag) {
  const own = { tagName: String(tag).toUpperCase(), textContent: '', value: '', hidden: false, disabled: false,
    checked: false, open: false, title: '', className: '', dataset: {}, style: {}, children: [], parentElement: null };
  const heard = {};
  const classes = new Set();
  own.classList = {
    add: function (name) { classes.add(name); },
    remove: function (name) { classes.delete(name); },
    toggle: function (name, on) { if (on) { classes.add(name); } else { classes.delete(name); } },
    contains: function (name) { return classes.has(name); },
  };
  own.append = function () {
    Array.from(arguments).forEach(function (child) {
      if (typeof child !== 'object') { return; }
      child.parentElement = own;
      own.children.push(child);
    });
  };
  own.prepend = function (child) { child.parentElement = own; own.children.unshift(child); };
  own.appendChild = function (child) { own.append(child); return child; };
  own.replaceChildren = function () { own.children = []; own.append.apply(own, arguments); };
  own.remove = function () {
    if (!own.parentElement) { return; }
    own.parentElement.children = own.parentElement.children.filter(function (child) { return child !== own; });
    own.parentElement = null;
  };
  own.all = function (test) {
    return own.children.flatMap(function (child) {
      return (test(child) ? [child] : []).concat(child.all ? child.all(test) : []);
    });
  };
  own.querySelectorAll = function (tag) { return own.all(function (child) { return child.tagName === tag.toUpperCase(); }); };
  own.querySelector = function (tag) { return own.querySelectorAll(tag)[0] || null; };
  Object.defineProperty(own, 'childNodes', { get: function () { return own.children; } });
  own.closest = function () { return own.parentElement || own; };
  own.addEventListener = function (name, act) { (heard[name] = heard[name] || []).push(act); };
  own.fire = function (name) { (heard[name] || []).forEach(function (act) { act({ target: own }); }); };
  own.click = function () { if (!own.disabled) { own.fire('click'); } };
  own.setAttribute = function (name, value) { own[name] = value; };
  own.getAttribute = function (name) { return own[name]; };
  own.hasAttribute = function (name) { return own[name] !== undefined; };
  own.getBoundingClientRect = function () { return { top: 0 }; };
  own.showModal = function () { own.open = true; };
  own.close = function () { own.open = false; };
  own.scrollIntoView = function () { /* nothing to scroll */ };
  own.focus = function () { /* no keyboard */ };
  return own;
}

globalThis.window = globalThis;
globalThis.innerHeight = 600;
globalThis.innerWidth = 800;
globalThis.scrollTo = function () { /* nothing to scroll */ };
globalThis.confirm = function () { return true; };
globalThis.addEventListener = function () { /* never fired */ };
globalThis.location = { hash: '', pathname: '/' };
globalThis.document = {
  documentElement: { lang: 'en', dataset: {} },
  body: element('body'),
  getElementById: function (id) {
    if (!byId.has(id)) { byId.set(id, element('div')); }
    return byId.get(id);
  },
  createElement: element,
  createTextNode: function (text) { const node = element('#text'); node.textContent = text; return node; },
  querySelectorAll: function () { return []; },
  querySelector: function () { return null; },
  addEventListener: function () { /* the page is started by the test */ },
};
globalThis.fetch = async function (path, init) {
  const form = Object.fromEntries(new URLSearchParams(init.body || ''));
  asked.push({ path: path, method: init.method, form: form });
  const answer = answers(path, init.method, form);
  const refused = answer instanceof Error;
  return { ok: !refused, status: refused ? 409 : 200, json: async function () { return refused ? { error: answer.message } : answer; } };
};
// Whatever was begun by a click is over.
function settled() { return new Promise(function (done) { setTimeout(done, 20); }); }
function print(value) { console.log(JSON.stringify(value)); }
