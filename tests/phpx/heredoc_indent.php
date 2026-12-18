<?php

namespace Cases;

class HeredocIndent
{
    public function run()
    {
        $name = 'ada';
        $items = ['x' => 1];
        $a = <<<'HTML'
            <div>
                {!! $content !!}
            </div>
            HTML;
        $b = <<<HTML
            Hello {$name}
              tab\there $name!
            end {$items['x']}
            HTML;
        $c = <<<TXT
plain $name
line\n2
TXT;
        $d = <<<EOT
          only text
            nested
          EOT;
        $e = <<<EOT
            $name
            EOT;
        return [$a, $b, $c, $d, $e];
    }
}
