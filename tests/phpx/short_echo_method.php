<?php

namespace Cases;

class ShortEchoMethod
{
    private function render($attrs, $items)
    {
        ob_start(); ?>
        <div <?= $attrs ?>>
            <?php foreach ($items as [$a, $b]) { ?>
                <i class="<?= $a ?>"><?= strtoupper($b) ?></i>
            <?php } ?>
        </div>
        <?php return ob_get_clean();
    }

    public function run()
    {
        return $this->render('class="x"', [['p', 'q'], ['r', 's']]);
    }
}
