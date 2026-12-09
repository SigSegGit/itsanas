
  // Where the account's machines are (/api/places). The choice is this
  // machine's alone. The way there is another application's or another
  // site's: it opens on a tap, never by itself, and is then told that point.
  // One that may be kilometres off says so in the words that are tapped.
  function wayLink(place) {
    const link = document.createElement('a');
    link.textContent = place.accuracy < 1000 ? t('Go there')
      : t('Go there, to within {distance}').replace('{distance}', Math.round(place.accuracy / 1000) + ' km');
    link.rel = 'noopener noreferrer';
    link.href = place.way;
    link.target = '_blank';
    return link;
  }
  // A machine with no position says which of four cases it is.
  const PLACE_SILENCE = {
    waiting: N('no position yet: waiting for the first one'),
    off: N('gives no position: its choice is off'),
  };
  function silence(machine) {
    if (PLACE_SILENCE[machine.said]) { return t(PLACE_SILENCE[machine.said]); }
    if (machine.said !== 'unheard') { return t('gives no position'); }
    return machine.seen ? t('has said nothing of its position yet') : t('never heard from by this machine');
  }
  function placeWords(machine) {
    const place = machine.place;
    const words = [machine.short + (machine.here ? ' \u00b7 ' + t('this machine') : '')];
    if (!place) {
      words.push(silence(machine));
    } else {
      words.push(place.lat.toFixed(5) + ', ' + place.lon.toFixed(5));
      words.push(place.typed ? t('written by hand')
        : t('within {distance}').replace('{distance}', place.accuracy < 1000 ? place.accuracy + ' m' : Math.round(place.accuracy / 1000) + ' km'));
      words.push(place.ahead ? t('dated in the future: a clock is wrong') : new Date(place.at * 1000).toLocaleString());
    }
    if (!machine.here && machine.seen) {
      words.push(t('last heard from {when}').replace('{when}', new Date(machine.seen * 1000).toLocaleString()));
    }
    if (machine.asked) {
      words.push(t('asked {when}: it answers at its next round, if it allows it').replace('{when}', new Date(machine.asked * 1000).toLocaleString()));
    }
    return words.join(' \u00b7 ');
  }
  // Another machine of the account is asked where it is now: it answers at
  // its next round, if its own switch allows it.
  function askButton(machine) {
    const button = document.createElement('button');
    button.type = 'button';
    button.textContent = t('Ask where it is now');
    button.addEventListener('click', async function () {
      const line = $('st-places-said');
      button.disabled = true;
      let reply;
      try { reply = await api('POST', '/api/places/ask', { device: machine.id }); } catch (e) { button.disabled = false; line.textContent = said(e.message); return; }
      showPlaces(reply);
      line.textContent = t('Asked. It answers at its next round that meets this ask, if it allows it: the ask holds 24 hours.');
    });
    return button;
  }
  // What the phone's system allows, as its app last said: refused, a part of
  // the app stops and the rest goes on. Each says what stops and opens the
  // phone's own settings, where alone it is changed.
  let placeAllowed = null;
  let placeTyped = false;
  function placePermission() {
    const asked = $('st-places-choice').dataset.kept;
    let why = '';
    if (placeAllowed && !placeTyped && asked && asked !== 'off') {
      if (placeAllowed.place === 'denied') {
        why = 'The phone does not let ITSaNAS know where it is: it gives no new position. Everything else works.';
      } else if (placeAllowed.place === 'off') {
        why = 'Location is turned off on this phone: it gives no new position. Everything else works.';
      } else if (asked === 'exact' && !placeAllowed.precise) {
        why = 'The phone gives ITSaNAS an approximate position only, not the exact one you chose.';
      } else if (placeAllowed.place === 'open') {
        why = placeAllowed.store
          ? 'This version of the app gives its position while it is open.'
          : 'The phone gives its position while the app is open. To find it with the app closed, allow it all the time.';
      }
    }
    $('st-permission-place').hidden = !why;
    if (why) { show($('st-permission-place-said'), why); }
    $('st-permission-place-go').hidden = Boolean(placeAllowed && placeAllowed.store && placeAllowed.place === 'open' && (asked !== 'exact' || placeAllowed.precise));
  }
  function permissions(host) {
    placeAllowed = host.permissions ? JSON.parse(host.permissions) : null;
    $('st-permission-notify').hidden = !placeAllowed || placeAllowed.notify;
    $('st-permission-install').hidden = !placeAllowed || placeAllowed.store || placeAllowed.install;
    placePermission();
  }
  function showRoute(route) {
    $('st-places-route').hidden = !route;
    if (route) { $('st-places-route').href = route.url; }
    $('st-places-route-said').textContent = !route ? t('No machine gave a position in the last 24 hours.')
      : route.left ? t('Not on it, the oldest places: {count}.').replace('{count}', route.left) : '';
  }
  // The choice stays disabled until this machine's state or its places have
  // said what it is: before, the select showed its first option as the choice.
  let choiceKnown = false;
  function choiceLoaded() {
    choiceKnown = true;
    $('st-places-choice').disabled = false;
  }
  function showPlaces(reply) {
    choiceLoaded();
    $('st-places-choice').dataset.kept = reply.choice;
    showRoute(reply.route);
    $('st-places-choice').value = reply.choice;
    $('st-places-hand').hidden = reply.choice === 'off';
    $('st-places-answer').checked = Boolean(reply.answer);
    $('st-places-answer').disabled = reply.choice === 'off';
    const list = $('st-places');
    list.textContent = '';
    let typed = false;
    reply.machines.forEach(function (machine) {
      const item = document.createElement('li');
      const label = document.createElement('span');
      label.textContent = placeWords(machine);
      item.appendChild(label);
      if (machine.place) { item.append(' · ', wayLink(machine.place)); }
      if (!machine.here) { item.append(' ', askButton(machine)); }
      if (machine.here && machine.place) { typed = machine.place.typed; }
      list.appendChild(item);
    });
    $('st-places-auto').hidden = !typed;
    placeTyped = typed;
    placePermission();
    $('st-places-said').textContent = reply.trouble ? said(reply.trouble) : '';
  }
  async function places(form) {
    const line = $('st-places-said');
    const choice = $('st-places-choice');
    // The service stops and starts again around the answer: seconds, in which
    // an unsaid wait read as "no machine" and as a choice that was not kept.
    const done = busy(line);
    choice.disabled = true;
    let reply;
    try { reply = form ? await api('POST', '/api/places', form) : await api('GET', '/api/places'); } catch (e) { done(); line.textContent = e.message; return; } finally { choice.disabled = !choiceKnown; }
    done();
    showPlaces(reply);
    if (form && !line.textContent) { line.textContent = t('Saved.'); }
  }
