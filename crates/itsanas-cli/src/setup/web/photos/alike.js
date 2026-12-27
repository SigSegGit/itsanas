  // ------------------------------------------------- photos that look alike
  //
  // As the phone does (Alike.kt): 128 bits of each small picture, compared by
  // the server. A suggestion: nothing goes but what the person sends away.
  const SQUARES = 8;
  const SOME = 3;
  const LOOKS = 60;
  let looking = false;
  // The groups on the page, each told which photos are still there.
  let groupsDrawn = [];

  function lookOf(pixels, size) {
    const across = SQUARES + 1;
    const light = [];
    for (let row = 0; row < across; row += 1) {
      const sums = new Array(across).fill(0);
      const counts = new Array(across).fill(0);
      const first = Math.floor(size * row / across);
      const last = Math.max(Math.floor(size * (row + 1) / across), first + 1);
      for (let y = first; y < last; y += 1) {
        for (let x = 0; x < size; x += 1) {
          const at = (y * size + x) * 4;
          const column = Math.floor(x * across / size);
          sums[column] += Math.floor((pixels[at] * 299 + pixels[at + 1] * 587 + pixels[at + 2] * 114) / 1000);
          counts[column] += 1;
        }
      }
      light.push(sums.map(function (sum, column) { return Math.floor(sum / Math.max(1, counts[column])); }));
    }
    let bits = '';
    for (let row = 0; row < SQUARES; row += 1) {
      for (let column = 0; column < SQUARES; column += 1) { bits += light[row][column] > light[row][column + 1] + SOME ? '1' : '0'; }
    }
    for (let row = 0; row < SQUARES; row += 1) {
      for (let column = 0; column < SQUARES; column += 1) { bits += light[row][column] > light[row + 1][column] + SOME ? '1' : '0'; }
    }
    return bits.match(/.{4}/g).map(function (four) { return parseInt(four, 2).toString(16); }).join('');
  }

  async function lookAt(shot) {
    let url = pictures.get(shot.key);
    if (!url) {
      await drawOne(shot).catch(function () { /* one this browser cannot draw */ });
      url = pictures.get(shot.key);
    }
    if (!url) { return ''; }
    const image = await imageOf(url).catch(function () { return null; });
    if (!image) { return ''; }
    const canvas = document.createElement('canvas');
    canvas.width = 128;
    canvas.height = 128;
    const pen = canvas.getContext('2d', { willReadFrequently: true });
    pen.imageSmoothingQuality = 'high';
    pen.drawImage(image, 0, 0, 128, 128);
    return lookOf(pen.getImageData(0, 0, 128, 128).data, 128);
  }

  async function findAlike() {
    if (looking) { return; }
    looking = true;
    try {
      let found = await api('POST', '/api/photos/alike', { utc: utc() });
      const unseen = found.unseen.map(shotOf);
      drawAlike(found.groups, unseen.length > 0);
      for (let at = 0; at < unseen.length && view === 'alike'; at += LOOKS) {
        const some = unseen.slice(at, at + LOOKS);
        await fetchPictures(some, false);
        const looks = {};
        const line = some.slice();
        const looker = async function () {
          for (let shot = line.pop(); shot; shot = line.pop()) { looks[shot.key] = await lookAt(shot); }
        };
        await Promise.all([looker(), looker(), looker(), looker()]);
        await keepDrawn();
        await api('POST', '/api/photos/looked', { looks: JSON.stringify(looks) });
        tell(t('{n} of {all} photos looked at').replace('{n}', Math.min(at + LOOKS, unseen.length)).replace('{all}', unseen.length));
      }
      if (unseen.length) {
        found = await api('POST', '/api/photos/alike', { utc: utc() });
        tell('');
        if (view === 'alike') { drawAlike(found.groups, false); }
      }
    } finally {
      looking = false;
    }
  }

  function drawAlike(groups, more) {
    const place = $('alike');
    place.replaceChildren();
    groupsDrawn = [];
    if (!groups.length) {
      if (more) { return; }
      const none = document.createElement('p');
      none.className = 'help';
      none.textContent = t('No photos look alike.');
      place.append(none);
      return;
    }
    groups.forEach(function (rows) { place.append(groupOf(rows.map(knownShot))); });
    drawPictures();
  }

  // A photo can leave by the viewer or another view: its group goes on without
  // it, or its button would send away the last one of the shot.
  function leaveGone() {
    const there = new Set(shots.map(function (shot) { return shot.path; }));
    groupsDrawn.forEach(function (group) { group.left(there); });
  }

  // The gallery's own, which knows of a photo's moving part.
  function knownShot(row) {
    return shots.find(function (shot) { return shot.path === row[0]; }) || shotOf(row);
  }

  function groupOf(rows) {
    const box = document.createElement('div');
    box.className = 'group';
    const shotsBox = document.createElement('div');
    shotsBox.className = 'shots';
    // The largest is kept to begin with.
    const kept = new Set([rows[0].path]);
    const away = document.createElement('button');
    away.type = 'button';
    const count = function () {
      const n = rows.length - kept.size;
      away.textContent = t('Put {n} in the trash').replace('{n}', n);
      // Never the whole group: photos deleted with all those like them are lost, not sorted.
      away.disabled = n === 0 || n === rows.length;
    };
    const drawShots = function () {
      shotsBox.replaceChildren();
      rows.forEach(function (shot) { shotsBox.append(alikeShot(rows, shot, kept, count)); });
    };
    drawShots();
    count();
    away.addEventListener('click', function () {
      attempt(async function () {
        const gone = rows.filter(function (shot) { return !kept.has(shot.path); });
        if (await discard(gone)) { box.remove(); }
      });
    });
    const all = document.createElement('button');
    all.type = 'button';
    all.textContent = t('Keep them all');
    all.addEventListener('click', function () {
      attempt(async function () {
        await api('POST', '/api/photos/keep', { keys: JSON.stringify(rows.map(function (shot) { return shot.key; })) });
        box.remove();
      });
    });
    const actions = document.createElement('div');
    actions.className = 'actions';
    actions.append(away, all);
    box.append(shotsBox, actions);
    groupsDrawn.push({ left: function (there) {
      const rest = rows.filter(function (shot) { return there.has(shot.path); });
      if (rest.length === rows.length) { return; }
      if (rest.length < 2) { box.remove(); return; }
      rows.splice(0, rows.length, ...rest);
      kept.forEach(function (path) { if (!there.has(path)) { kept.delete(path); } });
      if (!kept.size) { kept.add(rows[0].path); }
      drawShots();
      count();
    } });
    return box;
  }

  function alikeShot(rows, shot, kept, count) {
    const figure = document.createElement('figure');
    const box = document.createElement('div');
    box.className = 'cell still';
    const see = document.createElement('button');
    see.type = 'button';
    see.className = 'see';
    see.setAttribute('aria-label', nameOf(shot));
    see.append(picture(shot));
    see.addEventListener('click', function () { openViewer(rows, rows.indexOf(shot)); });
    box.append(see);
    const label = document.createElement('label');
    label.className = 'choice';
    const tick = document.createElement('input');
    tick.type = 'checkbox';
    tick.checked = kept.has(shot.path);
    const turned = function () {
      if (tick.checked) { kept.add(shot.path); } else { kept.delete(shot.path); }
      figure.classList.toggle('gone', !tick.checked);
      count();
    };
    tick.addEventListener('change', turned);
    label.append(tick, document.createTextNode(t('Keep')));
    const said = document.createElement('figcaption');
    said.textContent = sized(shot.size) + ' · ' + dated(shot.taken, { dateStyle: 'medium' });
    figure.append(box, label, said);
    figure.classList.toggle('gone', !tick.checked);
    return figure;
  }
