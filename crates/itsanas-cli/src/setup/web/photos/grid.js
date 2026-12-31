  // ------------------------------------------------------------- the gallery
  //
  // What the server says (`phone::photos`): one row a shot, newest first. The
  // grid draws only the rows in sight, so that fifty thousand photos scroll as
  // fifty do.

  // What the page's language list calls in Settings, and nothing here has.
  const current = '';
  function buildProgress() { draw(); }
  function markProgress() { /* no steps here */ }

  let shots = [];
  let memories = [];
  let albums = [];
  // The shots on the page now, in order; what is shown; the album open.
  let shown = [];
  let view = 'all';
  let openAlbum = '';
  const FAVOURITES = 'favourites';
  const chosen = new Set();
  // The last one chosen by hand: Shift takes all from there.
  let from = null;

  function shotOf(row) {
    return { path: row[0], size: row[1], taken: row[2], here: row[3] !== 0, film: row[4] === 1, key: row[5] };
  }

  function utc() { return String(-new Date().getTimezoneOffset() * 60); }

  function lang() { return document.documentElement.lang || 'en'; }

  // A shot's time is the person's own clock already: read as UTC, it is not moved.
  function dated(taken, how) {
    return new Date(taken * 1000).toLocaleString(lang(), Object.assign({ timeZone: 'UTC' }, how));
  }

  function monthOf(taken) {
    const day = new Date(taken * 1000);
    return day.getUTCFullYear() * 100 + day.getUTCMonth() + 1;
  }

  function nameOf(shot) { return shot.path.slice(shot.path.lastIndexOf('/') + 1); }

  function tell(text) {
    $('told').textContent = text;
    $('told').hidden = !text;
  }

  // Do `what`, and say what went wrong with it.
  async function attempt(what) {
    say('');
    try {
      return await what();
    } catch (error) {
      say(error.message);
      return undefined;
    }
  }

  async function reload() {
    const answer = await api('POST', '/api/photos', { utc: utc() });
    shots = answer.photos.map(shotOf);
    // A Live Photo is one photo, with the film it is the still of.
    answer.moving.forEach(function (row) { shots[row[0]].moving = { path: row[1], size: row[2] }; });
    memories = answer.memories;
    albums = answer.albums.map(function (row) { return { id: row[0], name: row[1], of: row[2], shared: row[3] }; });
    // The copies a shared album holds: they go with the photo, never alone.
    (answer.also || []).forEach(function (row) { shots[row[0]].also = row[1]; });
    const there = new Set(shots.map(function (shot) { return shot.path; }));
    chosen.forEach(function (path) { if (!there.has(path)) { chosen.delete(path); } });
    draw();
  }

  function albumOf(id) { return albums.find(function (album) { return album.id === id; }); }

  function isFavourite(shot) {
    const favourites = albumOf(FAVOURITES);
    return Boolean(favourites) && favourites.of.some(function (at) { return shots[at].path === shot.path; });
  }

  // Which shots the view and the words typed leave.
  function chooseShown() {
    let rows = shots;
    const album = openAlbum || (view === 'favourites' ? FAVOURITES : '');
    if (album) { rows = (albumOf(album) || { of: [] }).of.map(function (at) { return shots[at]; }); }
    if (view === 'films') { rows = shots.filter(function (shot) { return shot.film; }); }
    const words = searched($('find')).toLowerCase().split(/\s+/).filter(Boolean);
    if (words.length) {
      rows = rows.filter(function (shot) {
        const path = shot.path.toLowerCase();
        return words.every(function (word) { return path.includes(word); });
      });
    }
    shown = rows;
  }

  const GAP = 6;
  const MONTH = 44;
  // One line of the page each: a month's name, or a row of photos.
  let lines = [];
  let side = 160;
  let drawn = new Map();

  function layOut() {
    const width = $('grid').clientWidth;
    const least = width < 640 ? 100 : 150;
    const across = Math.max(2, Math.floor((width + GAP) / (least + GAP)));
    side = Math.floor((width - GAP * (across - 1)) / across);
    lines = [];
    let top = 0;
    let at = 0;
    while (at < shown.length) {
      const month = monthOf(shown[at].taken);
      let end = at;
      while (end < shown.length && monthOf(shown[end].taken) === month) { end += 1; }
      lines.push({ top: top, height: MONTH, month: month, taken: shown[at].taken });
      top += MONTH;
      for (; at < end; at += across) {
        lines.push({ top: top, height: side + GAP, first: at, last: Math.min(at + across, end) });
        top += side + GAP;
      }
      at = end;
    }
    $('grid').style.height = top + 'px';
  }

  // The first line that ends below `y`.
  function lineAt(y) {
    let low = 0;
    let high = lines.length;
    while (low < high) {
      const middle = (low + high) >> 1;
      if (lines[middle].top + lines[middle].height <= y) { low = middle + 1; } else { high = middle; }
    }
    return low;
  }

  function drawInSight() {
    // The covers of the albums are pictures too.
    if ($('grid').hidden) { drawPictures(); return; }
    const top = -$('grid').getBoundingClientRect().top;
    const ahead = window.innerHeight;
    const next = new Map();
    for (let at = lineAt(top - ahead); at < lines.length && lines[at].top < top + 2 * ahead; at += 1) {
      const line = lines[at];
      if (line.month) {
        const id = 'm' + line.month;
        next.set(id, drawn.get(id) || monthLine(line));
        continue;
      }
      for (let i = line.first; i < line.last; i += 1) {
        const shot = shown[i];
        const element = drawn.get(shot.path) || cell(shot, i);
        element.style.width = side + 'px';
        element.style.height = side + 'px';
        element.style.left = (i - line.first) * (side + GAP) + 'px';
        element.style.top = line.top + 'px';
        next.set(shot.path, element);
      }
    }
    drawn.forEach(function (element, id) { if (!next.has(id)) { element.remove(); } });
    // In the page's order, which is the keyboard's.
    let before = null;
    next.forEach(function (element) {
      if (element.previousSibling !== before || !element.parentNode) { $('grid').insertBefore(element, before ? before.nextSibling : $('grid').firstChild); }
      before = element;
    });
    drawn = next;
    drawPictures();
  }

  function monthLine(line) {
    const heading = document.createElement('h2');
    heading.textContent = dated(line.taken, { month: 'long', year: 'numeric' });
    heading.style.top = line.top + 'px';
    return heading;
  }

  function cell(shot, at) {
    const box = document.createElement('div');
    box.className = 'cell';
    const see = document.createElement('button');
    see.type = 'button';
    see.className = 'see';
    see.setAttribute('aria-label', nameOf(shot) + ', ' + dated(shot.taken, { dateStyle: 'long' }));
    see.addEventListener('click', function (event) {
      if (chosen.size && !event.shiftKey) { choose(shot, !chosen.has(shot.path), event); return; }
      if (event.shiftKey) { choose(shot, true, event); return; }
      openViewer(shown, at);
    });
    holdToChoose(see, shot);
    const tick = document.createElement('input');
    tick.type = 'checkbox';
    tick.checked = chosen.has(shot.path);
    tick.setAttribute('aria-label', t('Choose') + ' ' + nameOf(shot));
    tick.addEventListener('click', function (event) { choose(shot, tick.checked, event); });
    box.append(see, picture(shot), tick, marks(shot));
    see.append(box.querySelector('.picture'));
    box.classList.toggle('on', tick.checked);
    return box;
  }

  function marks(shot) {
    const said = document.createElement('span');
    said.className = 'marks';
    const signs = [];
    if (isFavourite(shot)) { signs.push('♥'); }
    if (!shot.here) { signs.push('☁'); }
    if (shot.film) { signs.push('▶'); }
    said.textContent = signs.join(' ');
    return said;
  }

  // A finger held on a photo chooses it, as on a phone.
  function holdToChoose(button, shot) {
    let timer = 0;
    let held = false;
    const over = function () { clearTimeout(timer); };
    button.addEventListener('pointerdown', function (event) {
      held = false;
      if (event.pointerType !== 'touch') { return; }
      timer = setTimeout(function () { held = true; choose(shot, true, event); }, 500);
    });
    ['pointerup', 'pointercancel', 'pointermove', 'pointerleave'].forEach(function (name) { button.addEventListener(name, over); });
    button.addEventListener('contextmenu', function (event) { if (held) { event.preventDefault(); } });
    button.addEventListener('click', function (event) {
      if (held) { event.stopImmediatePropagation(); held = false; }
    }, true);
  }

  function choose(shot, on, event) {
    const at = shown.indexOf(shot);
    const start = event.shiftKey && from !== null ? shown.indexOf(from) : at;
    const last = start < 0 ? at : start;
    for (let i = Math.min(at, last); i <= Math.max(at, last); i += 1) {
      if (on) { chosen.add(shown[i].path); } else { chosen.delete(shown[i].path); }
    }
    from = shot;
    drawChosen();
  }

  function drawChosen() {
    document.body.classList.toggle('choosing', chosen.size > 0);
    $('chosen').hidden = chosen.size === 0;
    $('chosen-count').textContent = t('{n} chosen').replace('{n}', chosen.size);
    $('chosen-out').hidden = !openAlbum || !mayAdd(albumOf(openAlbum));
    drawn.forEach(function (element, path) {
      const tick = element.querySelector('input');
      if (!tick) { return; }
      tick.checked = chosen.has(path);
      element.classList.toggle('on', tick.checked);
    });
  }

  function drawJump() {
    const jump = $('jump');
    jump.replaceChildren();
    const first = document.createElement('option');
    first.value = '';
    first.textContent = t('Go to a month');
    jump.append(first);
    lines.forEach(function (line, at) {
      if (!line.month) { return; }
      const option = document.createElement('option');
      option.value = String(at);
      option.textContent = dated(line.taken, { month: 'long', year: 'numeric' });
      jump.append(option);
    });
    jump.hidden = lines.length === 0 || $('grid').hidden;
  }

  function jumpTo() {
    const line = lines[Number($('jump').value)];
    if ($('jump').value === '' || !line) { return; }
    const top = $('grid').getBoundingClientRect().top + window.scrollY + line.top;
    window.scrollTo({ top: top - $('bar').offsetHeight });
    $('jump').value = '';
  }

  function emptyText() {
    if (searched($('find')).trim()) { return t('No photo has these words in its name or its folders.'); }
    if (openAlbum) { return t('This album is empty.'); }
    if (view === 'favourites') { return t('No favourite yet: open a photo and press the heart.'); }
    if (view === 'films') { return t('No film in this account yet.'); }
    return t('No photo in this account yet. Put some in the folder, or turn on photo backup on a phone.');
  }

  // Everything, from what is known now.
  function draw() {
    const cards = view === 'albums' && !openAlbum;
    const grid = !cards && view !== 'alike';
    document.querySelectorAll('#views button').forEach(function (button) {
      button.setAttribute('aria-pressed', String(button.dataset.view === view));
    });
    $('grid').hidden = !grid;
    $('albums').hidden = !cards;
    $('alike').hidden = view !== 'alike';
    leaveGone();
    $('find').hidden = !grid;
    $('album-head').hidden = !openAlbum;
    drawn.forEach(function (element) { element.remove(); });
    drawn = new Map();
    drawMemories(grid);
    if (cards) { drawAlbums(); }
    if (openAlbum) { $('album-name').textContent = (albumOf(openAlbum) || { name: '' }).name; }
    if (grid) { chooseShown(); layOut(); } else { shown = []; lines = []; }
    drawSharing();
    drawJump();
    $('empty').hidden = !grid || shown.length > 0;
    $('empty').textContent = $('empty').hidden ? '' : emptyText();
    drawChosen();
    drawInSight();
  }

  function drawMemories(grid) {
    const strip = $('memories');
    strip.replaceChildren();
    strip.hidden = !(grid && view === 'all' && !searched($('find')).trim() && memories.length);
    if (strip.hidden) { return; }
    memories.forEach(function (memory) {
      const years = memory[0];
      const rows = memory[1].map(function (at) { return shots[at]; });
      const said = years === 1 ? t('A year ago') : t('{n} years ago').replace('{n}', years);
      strip.append(card(rows[0], said, rows.length, function () { openViewer(rows, 0); }));
    });
  }

  function card(cover, name, count, act) {
    const button = document.createElement('button');
    button.type = 'button';
    button.className = 'card';
    const box = document.createElement('span');
    box.className = 'cover';
    if (cover) { box.append(picture(cover)); }
    const said = document.createElement('span');
    said.className = 'said';
    said.textContent = name;
    const many = document.createElement('span');
    many.className = 'count';
    many.textContent = String(count);
    said.append(many);
    button.append(box, said);
    button.addEventListener('click', act);
    return button;
  }
