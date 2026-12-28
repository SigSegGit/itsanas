  // ---------------------------------------------- shared with another account
  //
  // An album of the account shared with somebody, a few photos sent, and what
  // somebody offers (/api/shared, as Settings has it).
  function sharedLine(album) {
    const with_ = (album.shared || { with: [] }).with;
    return with_.map(function (one) {
      const text = one.gives
        ? (one.may_edit ? t('Shared with {name}, who can add photos.') : t('Shared with {name}, to look at.'))
        : (one.may_edit ? t('From {name}. You can both add photos.') : t('From {name}, to look at.'));
      return text.replace('{name}', one.name);
    }).join(' ');
  }

  // Whether photos may be put in an album, and taken out of it.
  function mayAdd(album) { return !album || !album.shared || album.shared.add; }

  function drawSharing() {
    const album = openAlbum && albumOf(openAlbum);
    $('album-shared').textContent = album ? sharedLine(album) : '';
    $('album-shared').hidden = !$('album-shared').textContent;
    $('album-stop').hidden = $('album-shared').hidden;
    $('album-share').hidden = !album || !album.of.length || !(mayAdd(album) && (!album.shared || album.shared.with.every(function (one) { return one.gives; })));
  }

  // Who it is for, and with an album whether they can add to it: the account's
  // name, or null.
  function askWho(title, ofAlbum) {
    const dialog = $('give');
    $('give-title').textContent = title;
    $('give-can').hidden = !ofAlbum;
    $('give-add').checked = false;
    $('give-name').value = '';
    return new Promise(function (done) {
      let answer = null;
      $('give-form').onsubmit = function () { answer = $('give-name').value.trim() || null; };
      $('give-no').onclick = function () { dialog.close(); };
      dialog.onclose = function () { done(answer); };
      dialog.showModal();
      $('give-name').focus();
    });
  }

  async function shareAlbum() {
    const album = albumOf(openAlbum);
    const name = await askWho(t('Share the album {name}').replace('{name}', album.name), true);
    if (!name) { return; }
    tell(t('One moment…'));
    try {
      await api('POST', '/api/shared', { action: 'album', album: album.id, name: name, can_add: String($('give-add').checked) });
    } finally { tell(''); }
    await reload();
    tell(t('Offered to {name}. It is copied into their account once they accept.').replace('{name}', name));
  }

  async function sendPhotos(rows) {
    const paths = batches(rows);
    if (paths.length > 1) { throw new Error(t('Too many photos to send at once: put them in an album and share it.')); }
    const name = await askWho(t('Send {n} photos').replace('{n}', rows.length), false);
    if (!name) { return; }
    tell(t('One moment…'));
    try {
      await api('POST', '/api/shared', { action: 'files', paths: paths[0].join('\n'), name: name });
    } finally { tell(''); }
    chosen.clear();
    await reload();
    tell(t('Offered to {name}. It is copied into their account once they accept.').replace('{name}', name));
  }

  async function stopAlbum() {
    if (!window.confirm(t('Stop sharing this album? You both keep the photos you have.'))) { return; }
    for (const one of albumOf(openAlbum).shared.with) {
      await api('POST', '/api/shared', { action: 'stop', id: one.id });
    }
    await reload();
  }

  function drawOffers(reply) {
    const place = $('offers');
    place.replaceChildren();
    reply.offers.forEach(function (offer) {
      const item = document.createElement('p');
      const said = document.createElement('span');
      said.textContent = t('{name} shares {folder} with you').replace('{name}', offer.name).replace('{folder}', offer.folder) + ' ';
      item.append(said);
      [['accept', t('Accept')], ['refuse', t('Refuse')]].forEach(function (one) {
        const button = document.createElement('button');
        button.type = 'button';
        button.textContent = one[1];
        button.addEventListener('click', function () {
          attempt(async function () {
            drawOffers(await api('POST', '/api/shared', { action: one[0], id: offer.id }));
            tell(one[0] === 'accept' ? t('Accepted. The photos come in a moment.') : t('Refused. Nothing was copied.'));
          });
        });
        item.append(button);
      });
      place.append(item);
    });
    place.hidden = !reply.offers.length;
  }

  function setupSharing() {
    $('album-share').addEventListener('click', function () { attempt(shareAlbum); });
    $('album-stop').addEventListener('click', function () { attempt(stopAlbum); });
    $('chosen-send').addEventListener('click', function () { attempt(function () { return sendPhotos(chosenRows()); }); });
    // Not said when it cannot be read: the photos are what was asked for.
    api('GET', '/api/shared').then(drawOffers, function () { $('offers').hidden = true; });
  }
