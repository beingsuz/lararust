<?php

namespace Cases;

class TryFlow
{
    public function run()
    {
        $out = [];
        foreach ([1, 2, 3, 4, 5] as $n) {
            try {
                if ($n === 2) {
                    continue;
                }
                if ($n === 4) {
                    break;
                }
                try {
                    if ($n === 3) {
                        throw new \RuntimeException("three");
                    }
                    $out[] = "ok $n";
                } finally {
                    $out[] = "finally $n";
                }
            } catch (\RuntimeException $e) {
                $out[] = $e->getMessage();
                continue;
            }
            $out[] = "after $n";
        }
        return [$out, $this->early()];
    }

    private function early()
    {
        foreach ([1, 2] as $i) {
            try {
                return "returned $i";
            } catch (\Exception $e) {
            }
        }
        return 'none';
    }
}
