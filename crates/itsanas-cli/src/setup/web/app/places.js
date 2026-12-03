
  // Where the account's machines are (/api/places). The choice is this
  // machine's alone. A map is another site's: it opens on a tap, never by
  // itself, and is then told that one point.
  function mapLink(place) {
    const link = document.createElement('a');
    link.textContent = t('Open in a map');
    link.rel = 'noopener noreferrer';
    link.href = place.map;
    link.target = '_blank';
    return link;
  }
  function placeWords(machine) {
    const place = machine.place;
    const words = [machine.short + (machine.here ? ' \u00b7 ' + t('this machine') : '')];
    if (!place) {
      words.push(t('gives no position'));
    } else {
      words.push(place.lat.toFixed(5) + ', ' + place.lon.toFixed(5));
      words.push(place.typed ? t('written by hand')
        : t('within {distance}').replace('{distance}', place.accuracy < 1000 ? place.accuracy + ' m' : Math.round(place.accuracy / 1000) + ' km'));
      words.push(place.ahead ? t('dated in the future: a clock is wrong') : new Date(place.at * 1000).toLocaleString());
    }
    if (!machine.here && machine.seen) {
      words.push(t('last heard from {when}').replace('{when}', new Date(machine.seen * 1000).toLocaleString()));
    }
    return words.join(' \u00b7 ');
  }
  function showPlaces(reply) {
    $('st-places-choice').value = reply.choice;
    $('st-places-hand').hidden = reply.choice === 'off';
    const list = $('st-places');
    list.textContent = '';
    let typed = false;
    reply.machines.forEach(function (machine) {
      const item = document.createElement('li');
      const label = document.createElement('span');
      label.textContent = placeWords(machine);
      item.appendChild(label);
      if (machine.place) { item.append(' · ', mapLink(machine.place)); }
      if (machine.here && machine.place) { typed = machine.place.typed; }
      list.appendChild(item);
    });
    $('st-places-auto').hidden = !typed;
    $('st-places-said').textContent = reply.trouble ? said(reply.trouble) : '';
  }
  async function places(form) {
    const line = $('st-places-said');
    line.textContent = '';
    try { showPlaces(form ? await api('POST', '/api/places', form) : await api('GET', '/api/places')); } catch (e) { line.textContent = e.message; return; }
    if (form && !line.textContent) { line.textContent = t('Saved.'); }
  }
