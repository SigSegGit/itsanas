  // ------------------------------------------------------------- one photo
  let row = [];
  let place = 0;
  // Counts what was opened: an answer for one already left is dropped.
  let turn = 0;

  function openViewer(rows, at) {
    row = rows.slice();
    place = at;
    if (!$('viewer').open) { $('viewer').showModal(); }
    look();
  }

  function closeViewer() {
    turn += 1;
    $('stage').replaceChildren();
    if ($('viewer').open) { $('viewer').close(); }
  }

  function step(by) {
    if (place + by < 0 || place + by >= row.length) { return; }
    place += by;
    look();
  }

  function viewerSays(text) {
    $('viewer-said').textContent = text;
    $('viewer-said').hidden = !text;
  }

  function drawViewerHead(shot) {
    $('viewer-what').textContent = nameOf(shot) + ' · ' +
      dated(shot.taken, { dateStyle: 'medium', timeStyle: 'short' }) + ' · ' + sized(shot.size);
    const loved = isFavourite(shot);
    $('viewer-favourite').textContent = loved ? '♥' : '♡';
    $('viewer-favourite').setAttribute('aria-pressed', String(loved));
    $('viewer-play').hidden = !shot.moving;
    $('viewer-before').hidden = place === 0;
    $('viewer-after').hidden = place === row.length - 1;
  }

  // Where a shot is read, waiting for it as long as it takes to come.
  async function addressOf(shot, mine) {
    for (;;) {
      const opened = await api('POST', '/api/photos/open', { path: shot.path });
      if (opened.url || mine !== turn) { return opened.url; }
      viewerSays(t('Coming from another machine…'));
      await new Promise(function (done) { setTimeout(done, 1500); });
      if (mine !== turn) { return ''; }
    }
  }

  async function look() {
    turn += 1;
    const mine = turn;
    const shot = row[place];
    drawViewerHead(shot);
    viewerSays(shot.here ? '' : t('Coming from another machine…'));
    const stage = $('stage');
    stage.replaceChildren();
    const small = pictures.get(shot.key);
    if (small) {
      const soft = document.createElement('img');
      soft.className = 'soft';
      soft.alt = '';
      soft.src = small;
      stage.append(soft);
    }
    try {
      const url = await addressOf(shot, mine);
      if (mine !== turn || !url) { return; }
      viewerSays('');
      shot.here = true;
      show1(shot, url, stage, mine);
    } catch (error) {
      if (mine === turn) { viewerSays(error.message); }
    }
  }

  // The three seconds around a Live Photo, over it, then the photo again.
  async function playMoving() {
    const shot = row[place];
    const mine = turn;
    const url = await addressOf(shot.moving, mine);
    const stage = $('stage');
    if (mine !== turn || !url || stage.querySelector('video')) { return; }
    viewerSays('');
    const film = document.createElement('video');
    const still = stage.querySelector('img');
    const over = function () { film.remove(); if (still) { still.hidden = false; } };
    film.autoplay = true;
    film.playsInline = true;
    film.onplaying = function () { if (still) { still.hidden = true; } };
    film.onended = over;
    film.onerror = function () {
      over();
      if (mine === turn) { viewerSays(t('This browser cannot show this kind of file. Download it to open it with another program.')); }
    };
    film.src = url;
    stage.append(film);
  }

  // The files of a photo: with its moving part, when it has one.
  function filesOf(rows) {
    return rows.flatMap(function (shot) { return shot.moving ? [shot, shot.moving] : [shot]; });
  }

  function show1(shot, url, stage, mine) {
    const big = document.createElement(shot.film ? 'video' : 'img');
    const ready = function () {
      if (mine !== turn) { return; }
      const soft = stage.querySelector('.soft');
      if (soft) { soft.remove(); }
      // The next one is ready before it is asked for, when it is here.
      const next = row[place + 1];
      if (next && next.here && !next.film) {
        api('POST', '/api/photos/open', { path: next.path }).then(function (opened) {
          if (opened.url) { new Image().src = opened.url; }
        }).catch(function () { /* opened in its turn */ });
      }
    };
    big.onerror = function () {
      if (mine !== turn) { return; }
      big.remove();
      viewerSays(t('This browser cannot show this kind of file. Download it to open it with another program.'));
    };
    if (shot.film) {
      big.controls = true;
      big.autoplay = true;
      big.playsInline = true;
      big.onloadeddata = ready;
    } else {
      big.alt = nameOf(shot);
      big.onload = ready;
    }
    big.src = url;
    stage.append(big);
  }

  // The browser's own download, one after the other.
  async function save(rows) {
    let why = '';
    for (const shot of filesOf(rows)) {
      let url = '';
      while (!url) {
        try {
          url = (await api('POST', '/api/photos/open', { path: shot.path })).url;
        } catch (error) {
          // One that cannot come does not keep the others.
          why = nameOf(shot) + ': ' + error.message;
          break;
        }
        if (!url) {
          tell(t('Coming from another machine…'));
          await new Promise(function (done) { setTimeout(done, 1500); });
        }
      }
      if (!url) { continue; }
      const link = document.createElement('a');
      link.href = url + '/save';
      link.download = nameOf(shot);
      document.body.append(link);
      link.click();
      link.remove();
      await new Promise(function (done) { setTimeout(done, 400); });
    }
    tell(why);
  }

  // Everything this page deletes goes to the account's trash, from which any
  // machine brings it back.
  async function discard(rows) {
    if (!rows.length) { return false; }
    const asked = rows.length === 1
      ? t('Put this photo in the trash, on every machine of the account?')
      : t('Put these {n} photos in the trash, on every machine of the account?').replace('{n}', rows.length);
    const copies = rows.flatMap(function (shot) { return shot.also || []; });
    if (!window.confirm(copies.length ? asked + '\n' + t('It also leaves the shared albums it is in, for the people you share them with.') : asked)) { return false; }
    let days = 0;
    const all = filesOf(rows).concat(copies.map(function (path) { return { path: path }; }));
    for (const paths of batches(all)) {
      const answer = await api('POST', '/api/photos/trash', { paths: paths.join('\n') });
      days = answer.days;
    }
    rows.forEach(function (shot) { chosen.delete(shot.path); });
    await reload();
    tell(t('{n} in the trash: they leave every machine in {days} days, unless one restores them.')
      .replace('{n}', rows.length).replace('{days}', days));
    return true;
  }

  // Paths by forms the server takes: 64 KiB, each byte written as three at worst.
  function batches(rows) {
    const all = [[]];
    let size = 0;
    rows.forEach(function (shot) {
      const weight = encodeURIComponent(shot.path).length + 8;
      if (size + weight > 48 * 1024 && all[all.length - 1].length) { all.push([]); size = 0; }
      size += weight;
      all[all.length - 1].push(shot.path);
    });
    return all;
  }

  function setupViewer() {
    $('viewer-close').addEventListener('click', closeViewer);
    $('viewer').addEventListener('close', closeViewer);
    $('viewer-before').addEventListener('click', function () { step(-1); });
    $('viewer-after').addEventListener('click', function () { step(1); });
    $('viewer-favourite').addEventListener('click', function () {
      attempt(async function () {
        const shot = row[place];
        await favourite([shot], !isFavourite(shot));
        drawViewerHead(refreshed(shot));
      });
    });
    $('viewer-album').addEventListener('click', function () { attempt(function () { return addToAlbum([row[place]]); }); });
    $('viewer-play').addEventListener('click', function () { attempt(playMoving); });
    $('viewer-save').addEventListener('click', function () { attempt(function () { return save([row[place]]); }); });
    $('viewer-trash').addEventListener('click', function () {
      attempt(async function () {
        const shot = row[place];
        if (!await discard([shot])) { return; }
        row.splice(place, 1);
        if (!row.length) { closeViewer(); return; }
        place = Math.min(place, row.length - 1);
        look();
      });
    });
    $('viewer').addEventListener('keydown', function (event) {
      // The arrows of a film are its own.
      if (event.target.tagName === 'VIDEO') { return; }
      if (event.key === 'ArrowLeft') { step(-1); }
      if (event.key === 'ArrowRight') { step(1); }
      if (event.key === 'Delete') { $('viewer-trash').click(); }
      if (event.key === 'f') { $('viewer-favourite').click(); }
    });
    let startX = null;
    let startY = 0;
    $('stage').addEventListener('touchstart', function (event) {
      startX = event.touches.length === 1 ? event.touches[0].clientX : null;
      startY = event.touches[0].clientY;
    }, { passive: true });
    $('stage').addEventListener('touchend', function (event) {
      if (startX === null) { return; }
      const across = event.changedTouches[0].clientX - startX;
      const down = event.changedTouches[0].clientY - startY;
      startX = null;
      if (Math.abs(across) > 60 && Math.abs(across) > 2 * Math.abs(down)) { step(across < 0 ? 1 : -1); }
    }, { passive: true });
  }

  // The same shot in the list just read again.
  function refreshed(shot) {
    const again = shots.find(function (other) { return other.path === shot.path; }) || shot;
    row[row.indexOf(shot)] = again;
    return again;
  }
