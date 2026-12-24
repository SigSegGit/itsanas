  // Room between accounts (/api/rooms): given to an account by its name, taken
  // from another. Read when the section opens; each button says what it did.
  function roomRow(list, words, label, form, said) {
    const item = holdingLine(words);
    const button = document.createElement('button');
    button.type = 'button';
    button.textContent = label;
    button.onclick = function () { rooms(form, said); };
    item.appendChild(document.createTextNode(' '));
    item.appendChild(button);
    list.appendChild(item);
  }
  function credits(thousandths) { return (thousandths / 1000).toFixed(3); }
  function showMonths(months) {
    const list = $('st-rooms-months');
    list.textContent = '';
    $('st-rooms-past').hidden = !months.length;
    months.forEach(function (month) {
      list.appendChild(holdingLine([new Date(month.from * 1000).toLocaleDateString(), month.name,
        (month.taken ? t('{count} test credits owed') : t('{count} test credits earned')).replace('{count}', credits(month.credits)),
        t('{size} kept on average').replace('{size}', gigabytes(month.average))]));
    });
  }
  function showRooms(reply) {
    const given = $('st-rooms-given');
    given.textContent = '';
    reply.given.forEach(function (room) {
      const words = [room.name, gigabytes(room.bytes),
        t('{size} used on this machine').replace('{size}', gigabytes(room.held))];
      if (room.ended) { words.push(t('ended')); }
      else if (room.until) { words.push(t('until {when}').replace('{when}', new Date(room.until * 1000).toLocaleDateString())); }
      if (room.price) {
        words.push(t('{price} for 1 TB a month').replace('{price}', credits(room.price)));
        words.push(t('{count} test credits this month, no money').replace('{count}', credits(room.owed)));
        words.push(t('{count} a month for each machine once full').replace('{count}', credits(room.full)));
      }
      roomRow(given, words, t('Give no more'), { action: 'give', name: room.name, gb: '0' },
        t('Given no more. What your machines already hold for them stays.'));
    });
    if (!reply.given.length) { given.appendChild(holdingLine([t('To nobody yet.')])); }
    $('st-rooms-off').hidden = reply.hosting || !reply.given.length;
    const from = $('st-rooms-from');
    from.textContent = '';
    reply.from.forEach(function (room) {
      const words = [room.name, room.machines
        ? t('{size} on {count} machines').replace('{size}', gigabytes(room.bytes)).replace('{count}', room.machines)
        : t('nothing said yet: they must give you room, and one of their machines must be on')];
      if (room.price) {
        words.push(t('{price} for 1 TB a month').replace('{price}', credits(room.price)));
        words.push(t('{count} test credits this month, no money').replace('{count}', credits(room.owed)));
      }
      roomRow(from, words, t('Take no more'), { action: 'leave', name: room.name }, t('Taken no more.'));
    });
    if (!reply.from.length) { from.appendChild(holdingLine([t('From nobody yet.')])); }
    showMonths(reply.months);
    $('st-rooms-earned').textContent = reply.earned
      ? t('This account may keep {size} more: each file takes its place on two machines.').replace('{size}', gigabytes(reply.earned)) : '';
  }
  async function rooms(form, said) {
    const line = $('st-rooms-said');
    const done = busy(line);
    let reply;
    try { reply = await api(form ? 'POST' : 'GET', '/api/rooms', form); } catch (e) { done(); line.textContent = e.message; return; }
    done();
    showRooms(reply);
    if (said) { line.textContent = said; }
  }
  function giveRoom() {
    rooms({ action: 'give', name: $('st-rooms-name').value, gb: $('st-rooms-gb').value, days: $('st-rooms-days').value, credits: $('st-rooms-price').value },
      t('Given. On their side, they take room from your account name.'));
  }
  function takeRoom() {
    rooms({ action: 'from', name: $('st-rooms-from-name').value },
      t('Done. Copies go to their machines from the next round.'));
  }
