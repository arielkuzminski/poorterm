# 06 — Odznaki, kolory, subskrypcje

**Status:** szkielet

## Cel
Odtworzyć kolory nicków, odznaki (ikony przy nicku) i informacje o subskrypcjach.

## Fakty potwierdzone (2026-12-04)
- Prefiksy rang IRC: `~` (q), `@` (o), `%` (h), `+` (v).
- Serwer ogłasza CAP `poorchat.net/color`, `poorchat.net/subscription`, `poorchat.net/subscriptiongifter`,
  `poorchat.net/user-id`.
- `replymessage` zawiera `user_channel_subscription` z polami `months` i `badge`.
- W przeglądarce przy nickach widać kolorowe ikony (romb, gwiazdka, prezent).

## Pytania otwarte
1. W jakiej postaci przychodzi kolor nicka (hex? indeks palety?)?
2. Skąd brać obrazki odznak? Czy da się je zastąpić znakami Unicode i kolorem?
3. Co oznaczają poszczególne ikony (ranga, subskrypcja, liczba miesięcy, prezent)?
4. Kiedy przychodzą komunikaty o nowych i podarowanych subskrypcjach i jak wyglądają?

## Metoda badania
- Podsłuch z tymi CAP i porównanie ze zrzutami z przeglądarki ([zadanie 3](../user-todo.md)).

## Kryterium zakończenia
Tabela: znacznik → znaczenie → sposób wyświetlenia w terminalu.

## Wyniki
_Puste._

## Wpływ na ADR
Brak.
