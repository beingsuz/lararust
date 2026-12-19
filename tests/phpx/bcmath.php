<?php

namespace Cases;

class Bcmath
{
    public function run()
    {
        $out = [];
        $pairs = [['10', '3'], ['-10', '3'], ['0.5', '-0.25'], ['0001.2300', '0'], ['-0.0001', '0.0001'], ['99999999999999999999.99999', '0.00001'], ['', '7']];
        foreach ($pairs as [$a, $b]) {
            foreach ([0, 2, 5] as $scale) {
                $out[] = [bcadd($a, $b, $scale), bcsub($a, $b, $scale), bcmul($a, $b, $scale), bccomp($a, $b, $scale)];
                $out[] = $b === '0' ? null : [bcdiv($a, $b, $scale), bcmod($a, $b, $scale), bcdivmod($a, $b, $scale)];
            }
        }
        $out[] = [bcpow('2', '64'), bcpow('1.5', '3', 2), bcpow('2', '-3', 4), bcpow('-1.11', '5', 10), bcpow('0', '0')];
        $out[] = [bcsqrt('2', 20), bcsqrt('0.0004', 3), bcsqrt('1000000'), bcsqrt('-0', 2)];
        $out[] = [bcpowmod('4', '13', '497'), bcpowmod('-4', '3', '5'), bcpowmod('123456789', '987654321', '1000000007', 2)];
        $out[] = [bcfloor('-1.5'), bcfloor('2.9'), bcceil('-0.5'), bcceil('1.0001')];
        $out[] = [bcround('1.555', 2), bcround('-1.005', 2), bcround('1250', -2), bcround('-0.4'), bcround('1.5', 3)];
        $previous = bcscale(4);
        $out[] = [$previous, bcadd('1', '2'), bcdiv('1', '3'), bcscale(), ini_get('bcmath.scale')];
        bcscale($previous);
        $out[] = [bcscale(), bcdiv(num2: '3', num1: '10', scale: 3)];
        $calls = [
            fn () => bcadd('1e5', '1'),
            fn () => bcsub('1', 'abc'),
            fn () => bcmul('1', '2', -1),
            fn () => bcdiv('1', '0'),
            fn () => bcmod('1', '0.00'),
            fn () => bcpow('2', '1.5'),
            fn () => bcpow('0', '-2'),
            fn () => bcsqrt('-4'),
            fn () => bcpowmod('4', '-1', '5'),
            fn () => bcpowmod('4.5', '1', '5'),
            fn () => bcpowmod('4', '1', '0'),
            fn () => bcscale(-5),
            fn () => bcround('x'),
        ];
        foreach ($calls as $call) {
            try {
                $out[] = $call();
            } catch (\Throwable $e) {
                $out[] = get_class($e) . ': ' . $e->getMessage();
            }
        }
        return $out;
    }
}
