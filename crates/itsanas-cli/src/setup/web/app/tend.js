  // Looking after a machine that has no screen from this one: the space it
  // offers, and a pause. Each is asked through the account's own machines and
  // done when the two meet, so the answer comes back in a moment or later.
  let tendLooks = 0;
  async function tendAsk(form, said) {
    try {
      const reply = await api('POST', '/api/tend', form);
      tendLooks = 0;
      drawMachines(reply);
    } catch (e) { said.textContent = e.message; }
  }
  // Another round now and then while an ask waits: the answer comes with one.
  function hearTended(reply) {
    const waits = Object.values(reply.tending).some(function (machine) { return machine.waits; });
    if (!waits || tendLooks >= 6 || document.hidden) { return; }
    tendLooks += 1;
    setTimeout(function () {
      // Not under somebody who types another number.
      if ($('st-machines').contains(document.activeElement)) { hearTended(reply); return; }
      api('POST', '/api/tend', {}).then(drawMachines, function () { /* asked again at the next look */ });
    }, 10000);
  }
  async function letTend() {
    const box = $('st-tended');
    try {
      drawMachines(await api('POST', '/api/tend', { allow: box.checked ? 'on' : 'off' }));
      $('st-tended-said').textContent = t('Saved.');
    } catch (e) {
      box.checked = !box.checked;
      $('st-tended-said').textContent = e.message;
    }
  }
  function tendWords(tending) {
    if (tending.waits) { return t('Asked: it does it the next time the two meet, within 24 hours.'); }
    const answer = tending.answer;
    if (!answer) { return ''; }
    if (answer.is === 'done') { return t('Done, as you asked.'); }
    if (answer.is === 'most') { return t('Not changed: its disk can offer {size} at most.').replace('{size}', gigabytes(answer.bytes)); }
    if (answer.is === 'least') { return t('Not changed: for the files it keeps, it must offer at least {size}.').replace('{size}', gigabytes(answer.bytes)); }
    return t('It could not do what you asked.');
  }
  function tendMachine(item, machine, tending) {
    if (!tending.allows) { return; }
    const row = document.createElement('div');
    row.className = 'controls';
    const said = document.createElement('p');
    said.className = 'said';
    said.setAttribute('role', 'status');
    const button = function (words, act) {
      const one = document.createElement('button');
      one.type = 'button';
      one.textContent = words;
      one.addEventListener('click', act);
      row.appendChild(one);
    };
    const offer = document.createElement('input');
    offer.type = 'number';
    offer.min = '0';
    offer.step = '1';
    offer.className = 'short';
    offer.value = Math.floor(tending.offer / 1073741824);
    const label = document.createElement('label');
    label.append(t('Space it offers, in GB') + ' ', offer);
    row.appendChild(label);
    button(t('Save'), function () {
      if (offer.value === '') { said.textContent = t('Type a whole number of GB.'); return; }
      tendAsk({ device: machine.id, offerGb: offer.value }, said);
    });
    if (tending.paused) {
      button(t('Resume'), function () { tendAsk({ device: machine.id, pause: 0 }, said); });
    } else {
      button(t('Pause for 8 hours'), function () { tendAsk({ device: machine.id, pause: 8 * 3600 }, said); });
    }
    said.textContent = tendWords(tending);
    if (tending.paused) {
      const paused = document.createElement('p');
      paused.className = 'help';
      paused.textContent = t('Syncing is paused there.');
      item.appendChild(paused);
    }
    item.append(row, said);
  }

