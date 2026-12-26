  // ------------------------------------------------------- the small pictures
  //
  // Asked for by the handful, for what is in sight. One the server does not
  // have is drawn here from the photo itself, when the photo is on this
  // machine, and handed back to be kept sealed.

  const SMALL = 320;
  // A form is 64 KiB at most, and a picture grows by a third on its way.
  const MOST_SENT = 44 * 1024;
  const KEPT = 3000;
  const HANDFUL = 40;
  const DRAWERS = 2;
  // By key: the address of the picture, or '' for one that cannot be drawn.
  const pictures = new Map();
  let asking = false;
  const toDraw = [];
  let drawing = 0;
  let toKeep = [];
  let keeping = 0;

  // The place of a shot's small picture: filled by drawPictures.
  function picture(shot) {
    const place = document.createElement('span');
    place.className = 'picture none';
    place.dataset.key = shot.key;
    place.textContent = nameOf(shot);
    place.shot = shot;
    const known = pictures.get(shot.key);
    if (known) { fill(place, known); }
    return place;
  }

  function fill(place, url) {
    const image = document.createElement('img');
    image.alt = '';
    image.draggable = false;
    image.src = url;
    place.classList.remove('none');
    place.replaceChildren(image);
  }

  function fillAll(key, url) {
    document.querySelectorAll('.picture.none[data-key="' + key + '"]').forEach(function (place) { fill(place, url); });
  }

  function remember(key, blob) {
    pictures.set(key, blob ? URL.createObjectURL(blob) : '');
    if (blob) { fillAll(key, pictures.get(key)); }
    if (pictures.size > KEPT) {
      const first = pictures.keys().next().value;
      if (pictures.get(first)) { URL.revokeObjectURL(pictures.get(first)); }
      pictures.delete(first);
    }
  }

  function bytesOf(text) {
    const raw = atob(text.replace(/-/g, '+').replace(/_/g, '/'));
    const bytes = new Uint8Array(raw.length);
    for (let at = 0; at < raw.length; at += 1) { bytes[at] = raw.charCodeAt(at); }
    return bytes;
  }

  async function textOf(blob) {
    const bytes = new Uint8Array(await blob.arrayBuffer());
    let raw = '';
    for (let at = 0; at < bytes.length; at += 4096) { raw += String.fromCharCode.apply(null, bytes.subarray(at, at + 4096)); }
    return btoa(raw).replace(/\+/g, '-').replace(/\//g, '_').replace(/=+$/, '');
  }

  // The empty places of the page, nearest the sight first.
  function wanted() {
    const middle = window.innerHeight / 2;
    return Array.from(document.querySelectorAll('.picture.none'))
      .filter(function (place) { return !pictures.has(place.dataset.key); })
      .map(function (place) { return { shot: place.shot, far: Math.abs(place.getBoundingClientRect().top - middle) }; })
      .sort(function (a, b) { return a.far - b.far; })
      .map(function (it) { return it.shot; });
  }

  async function drawPictures() {
    if (asking) { return; }
    asking = true;
    try {
      for (let rows = wanted(); rows.length; rows = wanted()) {
        await fetchPictures(rows.slice(0, HANDFUL), true);
        // Fast scrolling: only what is still in sight is worth the next one.
        if (rows.length <= HANDFUL && !wanted().length) { break; }
      }
    } catch (error) {
      say(error.message);
    }
    asking = false;
  }

  // Have the pictures the server keeps for `rows`; those it lacks are put in
  // the line to be drawn when `draws`.
  async function fetchPictures(rows, draws) {
    const keys = Array.from(new Set(rows.map(function (shot) { return shot.key; })));
    const found = await api('POST', '/api/photos/thumbs', { keys: keys.join('\n') });
    rows.forEach(function (shot) {
      if (pictures.get(shot.key)) { return; }
      if (found[shot.key]) {
        remember(shot.key, new Blob([bytesOf(found[shot.key])], { type: 'image/jpeg' }));
      } else if (!pictures.has(shot.key)) {
        remember(shot.key, null);
        if (draws && shot.here) { toDraw.push(shot); }
      }
    });
    if (draws) { drawNext(); }
  }

  function drawNext() {
    // The last asked for is the one in sight.
    while (drawing < DRAWERS && toDraw.length) {
      drawing += 1;
      drawOne(toDraw.pop()).catch(function () { /* its name stays */ }).then(function () {
        drawing -= 1;
        drawNext();
      });
    }
    if (!drawing && !toDraw.length) { keepDrawn(); }
  }

  // Draw a shot small from its original; the blob, or null when this browser
  // cannot. Kept by the server.
  async function drawOne(shot) {
    const opened = await api('POST', '/api/photos/open', { path: shot.path });
    if (!opened.url) { return null; }
    const source = await (shot.film ? frameOf(opened.url) : imageOf(opened.url));
    const blob = await shrink(source);
    if (shot.film) { source.removeAttribute('src'); source.load(); }
    if (!blob) { return null; }
    remember(shot.key, blob);
    const line = shot.key + ' ' + await textOf(blob);
    keeping += line.length;
    toKeep.push(line);
    if (keeping > MOST_SENT) { await keepDrawn(); }
    return blob;
  }

  async function keepDrawn() {
    if (!toKeep.length) { return; }
    const lines = toKeep;
    toKeep = [];
    keeping = 0;
    while (lines.length) {
      let sent = [lines.pop()];
      let size = sent[0].length;
      while (lines.length && size + lines[lines.length - 1].length < MOST_SENT) {
        size += lines[lines.length - 1].length;
        sent.push(lines.pop());
      }
      await api('POST', '/api/photos/drawn', { pictures: sent.join('\n') }).catch(function () { /* drawn again next time */ });
    }
  }

  function imageOf(url) {
    return new Promise(function (done, failed) {
      const image = new Image();
      image.onload = function () { done(image); };
      image.onerror = failed;
      image.src = url;
    });
  }

  // A film, stopped on a picture of its first second.
  function frameOf(url) {
    return new Promise(function (done, failed) {
      const film = document.createElement('video');
      const late = setTimeout(failed, 20000);
      film.muted = true;
      film.playsInline = true;
      film.preload = 'auto';
      film.onerror = failed;
      film.onloadeddata = function () { film.currentTime = Math.min(1, (film.duration || 0) / 2); };
      film.onseeked = function () { clearTimeout(late); done(film); };
      film.src = url;
    });
  }

  // A square of its middle, as the grid shows it. JPEG, small enough to send.
  function shrink(source) {
    const width = source.naturalWidth || source.videoWidth;
    const height = source.naturalHeight || source.videoHeight;
    if (!width || !height) { return Promise.resolve(null); }
    const square = Math.min(width, height);
    const canvas = document.createElement('canvas');
    canvas.width = Math.min(SMALL, square);
    canvas.height = canvas.width;
    const pen = canvas.getContext('2d');
    pen.imageSmoothingQuality = 'high';
    pen.fillStyle = '#ffffff';
    pen.fillRect(0, 0, canvas.width, canvas.height);
    pen.drawImage(source, (width - square) / 2, (height - square) / 2, square, square, 0, 0, canvas.width, canvas.height);
    const save = function (quality) {
      return new Promise(function (done) { canvas.toBlob(done, 'image/jpeg', quality); });
    };
    return save(0.75).then(function (blob) {
      return blob && blob.size > MOST_SENT * 0.7 ? save(0.4) : blob;
    });
  }
