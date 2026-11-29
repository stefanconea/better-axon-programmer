; -----------------------------------------------------------------------------
; Axon MK2 startup-jingle mod — 8051 assembly reference
; -----------------------------------------------------------------------------
; This file is a HUMAN-READABLE annotation of the bytes emitted by
; tools/patch_startup_jingle.py. The patcher does not assemble this file —
; the byte array in the Python script is the source of truth. If you edit
; this file, mirror the change there (and vice versa).
;
; Target: Nuvoton N76E003 (8051 core, 16 MHz HIRC, 1T instruction timing).
; Lives in the 0x1C00..0x1DFF flash sector, already erased by the stock
; programmer ($1C00 directive).
; -----------------------------------------------------------------------------

; ---- SFR shorthands (N76E003) ---------------------------------------------
PWMPH   equ 0D1h   ; PWM common period high byte
PWMPL   equ 0D9h   ; PWM common period low byte
PWM2H   equ 0D4h   ; PWM channel 2 duty high byte (motor-drive output)
PWM2L   equ 0DCh   ; PWM channel 2 duty low  byte
PWMCON0 equ 0D8h   ; PWM control 0: bit 7 = PWMRUN, bit 6 = LOAD

; ---- Entry hook (reset handler redirect) -----------------------------------
; Stock firmware's reset handler ends at 0x1A05 with  LJMP 0x0476  (`02 04 76`).
; We change those three bytes in place to  LJMP 0x1C70  (`02 1C 70`) so the
; reset handler now jumps into our trampoline instead of straight into main.
;
;   org  1A05h
;   ljmp Trampoline     ; was `ljmp 0476h`

; ---- Trampoline -----------------------------------------------------------
; Three-byte call to the jingle player, then three-byte jump to the original
; main entry so the stock main runs exactly as before (the stack is clean
; because PlayJingle balanced its own LCALL/RET).
;
        org  1C70h
Trampoline:
        lcall PlayJingle        ; 12 1C 80
        ljmp  0476h             ; 02 04 76

; ---- PlayJingle -----------------------------------------------------------
; Walks the table at 0x1D00. Each entry is three bytes:
;    period_hi, period_lo, duration_ticks
; A period_hi of 0xFFh marks end-of-table. For each note we:
;   - load the 16-bit period into PWMPH:PWMPL,
;   - set PWM2 duty to period / 2 (50% duty square wave),
;   - assert LOAD + PWMRUN in PWMCON0,
;   - burn duration_ticks nested-DJNZ delay slots (~10-16 ms each at 16 MHz).
; At end-of-table we silence PWM2 and clear PWMRUN before returning.

        org  1C80h
PlayJingle:
        mov   dptr, #Melody     ; 90 1D 00
NoteLoop:
        clr   a                 ; E4
        movc  a, @a+dptr        ; 93    period hi
        mov   b, a              ; F5 F0
        cjne  a, #0FFh, notend  ; B4 FF 09
; --- terminator path (A was 0xFF) ------------------------------------------
        clr   a                 ; E4
        mov   PWM2H, a          ; F5 D4
        mov   PWM2L, a          ; F5 DC  silence the motor coil
        anl   PWMCON0, #3Fh     ; 53 D8 3F  clear PWMRUN + LOAD
        ret                     ; 22
; --- play this note --------------------------------------------------------
notend:
        mov   a, #1             ; 74 01
        movc  a, @a+dptr        ; 93    period lo
        mov   r7, a             ; FF
        mov   a, #2             ; 74 02
        movc  a, @a+dptr        ; 93    duration
        mov   r6, a             ; FE
        inc   dptr              ; A3 \
        inc   dptr              ; A3  }  advance past this 3-byte entry
        inc   dptr              ; A3 /
        mov   PWMPH, b          ; 85 F0 D1
        mov   PWMPL, r7         ; 8F D9
        mov   a, b              ; E5 F0
        clr   c                 ; C3
        rrc   a                 ; 13    A = period_hi >> 1
        mov   PWM2H, a          ; F5 D4
        mov   a, r7             ; EF
        rrc   a                 ; 13    A = period_lo >> 1 w/ bit from hi
        mov   PWM2L, a          ; F5 DC
        orl   PWMCON0, #0C0h    ; 43 D8 C0  LOAD | PWMRUN
; --- delay r6 "ticks" -------------------------------------------------------
Delay0:
        mov   r5, #0FFh         ; 7D FF
Delay1:
        mov   r4, #0FFh         ; 7C FF
Delay2:
        djnz  r4, Delay2        ; DC FE
        djnz  r5, Delay1        ; DD FA
        djnz  r6, Delay0        ; DE F6
        sjmp  NoteLoop          ; 80 C7

; ---- Melody table ---------------------------------------------------------
; Original 5-note ascending-arpeggio chime: G5 → C6 → E6 → G6 → C7 (a
; C-major arpeggio rising from G5 to C7, resolving up an octave). About
; 1.0 s total duration. Period = round(16_000_000 / frequency_Hz).

        org  1D00h
Melody:
        db   4Fh, 0B8h, 0Ah     ;  G5   784 Hz  10 ticks (~160 ms)
        db   3Bh, 0B2h, 0Ah     ;  C6  1047 Hz  10 ticks (~160 ms)
        db   2Fh, 63h,  0Ah     ;  E6  1319 Hz  10 ticks (~160 ms)
        db   27h, 0DCh, 10h     ;  G6  1568 Hz  16 ticks (~260 ms)
        db   1Dh, 0D9h, 18h     ;  C7  2093 Hz  24 ticks (~380 ms)
        db   0FFh, 0FFh, 00h    ;  terminator (period_hi == 0xFF)

        end
