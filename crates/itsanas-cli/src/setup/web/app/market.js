  // Room for rent (/api/market): shown only where the network keeps accounts of
  // it. Every sum comes from the ledger, written as it says it.
  function euros(amount) { return amount + ' €'; }
  function marketRow(list, words, label, form) {
    const item = holdingLine(words);
    if (label) {
      const button = document.createElement('button');
      button.type = 'button';
      button.textContent = label;
      button.onclick = function () { market(typeof form === 'function' ? form() : form); };
      item.appendChild(document.createTextNode(' '));
      item.appendChild(button);
    }
    list.appendChild(item);
  }
  function marketList(id, rows, none, draw) {
    const list = $(id);
    list.textContent = '';
    rows.forEach(function (row) { draw(list, row); });
    if (!rows.length) { list.appendChild(holdingLine([none])); }
  }
  function until(unix) {
    return t('until {when}').replace('{when}', new Date(unix * 1000).toLocaleDateString());
  }
  function perMonth(price) { return t('{price} for 1 TB a month').replace('{price}', euros(price)); }
  function showMarket(reply) {
    $('st-market').hidden = !reply.there;
    if (!reply.there) { return; }
    $('st-market-rehearsal').hidden = !reply.rehearsal;
    $('st-market-account').textContent = t('{free} on the account, {held} set aside for what you rent, {leaving} being paid out')
      .replace('{free}', euros(reply.free)).replace('{held}', euros(reply.held)).replace('{leaving}', euros(reply.leaving));
    $('st-market-terms').textContent = t('{share} % of what is earned stays with the network. Paid out from {least}.')
      .replace('{share}', reply.commission / 10).replace('{least}', euros(reply.least));
    marketList('st-market-others', reply.others, t('Nobody offers any at the moment.'), function (list, row) {
      const words = [gigabytes(row.left), perMonth(row.price), row.country || t('country not said'), until(row.until)];
      if (!row.allowed) { words.push(t('outside the countries of your copies')); }
      marketRow(list, words, row.allowed && t('Rent'), function () {
        return { action: 'take', id: row.id, gb: $('st-market-gb').value, time: $('st-market-months').value };
      });
    });
    marketList('st-market-leases', reply.leases, t('Nothing rented yet.'), function (list, row) {
      const words = [row.hosting ? t('You keep') : t('You rent'), gigabytes(row.bytes),
        t('{price} a month when full').replace('{price}', euros(row.month)), t('{price} paid').replace('{price}', euros(row.paid)),
        row.runs ? until(row.until) : row.closed ? t('settled') : t('ended, settled within days')];
      marketRow(list, words, row.runs && t('End it'), { action: 'end', id: row.id });
    });
    marketList('st-market-offers', reply.offers, t('Nothing offered yet.'), function (list, row) {
      const words = [gigabytes(row.bytes), perMonth(row.price), t('{size} rented').replace('{size}', gigabytes(row.rented)),
        row.here ? t('on this machine') : t('on another machine'), row.open ? until(row.until) : t('ended')];
      marketRow(list, words, row.open && t('Withdraw'), { action: 'withdraw', id: row.id });
    });
  }
  async function market(form) {
    const line = $('st-market-said');
    const done = busy(line);
    let reply;
    try { reply = await api(form ? 'POST' : 'GET', '/api/market', form); } catch (e) { done(); line.textContent = e.message; return; }
    done();
    showMarket(reply);
    line.textContent = t(reply.said || '');
  }
  function offerRoom() {
    market({ action: 'offer', gb: $('st-market-offer-gb').value, amount: $('st-market-price').value });
  }
  function payIn() { market({ action: 'payin', amount: $('st-market-amount').value }); }
  function cashOut() { market({ action: 'cash', amount: $('st-market-amount').value }); }
