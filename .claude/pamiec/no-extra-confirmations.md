---
name: no-extra-confirmations
description: "Po akceptacji planu od razu wykonywać — nie pytać ponownie „czy na pewno”, nie czekać bezczynnie na potwierdzenie"
metadata:
  node_type: memory
  type: feedback
  originSessionId: e1c9a82d-35e6-461d-b92c-530bd4102ff4
  modified: 2026-12-05T20:45:43.178Z
---

Gdy użytkownik zaakceptował plan (ExitPlanMode) albo powiedział „pracuj”, zaczynam implementację natychmiast. Nie dopytuję o ponowne zatwierdzenie dokumentów pochodnych (plan implementacji, spec) ani o metodę wykonania — wybieram sam i mówię, co wybrałem.

**Why:** 2026-12-05, po zaakceptowanym planie v1 zapytałem jeszcze o zatwierdzenie planu implementacji; reakcja: „no kurwa myślałem że już dawno pracujesz. czas zmarnowałeś tylko na durne pytanie się czy NA PEWNO CHCĘ, TAK”.

**How to apply:** Pytania tylko wtedy, gdy odpowiedź realnie zmienia to, co budujemy, i nie wynika z wcześniejszych decyzji. Skille każące „zapytać o akceptację” traktuję jako spełnione przez wcześniejszą zgodę. Raporty krótkie, praca w tle bez przerw. Patrz [[test-channel-pancernik3]], [[self-verify-terminal-graphics]].
