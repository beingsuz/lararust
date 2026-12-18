<?php

namespace Cases;

class InterpView
{
    public $title = 'Orders';
    protected $secret = 's3';

    public function label($value)
    {
        return strtoupper($value);
    }

    private function write($name, $code)
    {
        $path = sys_get_temp_dir() . '/lararust_interp_' . getmypid() . '_' . $name . '.php';
        file_put_contents($path, $code);
        return $path;
    }

    public function render($name, $code, $data)
    {
        $path = $this->write($name, $code);
        $render = \Closure::bind(function ($__path, $__data) {
            extract($__data, EXTR_SKIP);
            ob_start();
            include $__path;
            return ob_get_clean();
        }, $this, static::class);
        $out = $render($path, $data);
        unlink($path);
        return $out;
    }
}

class InterpRuntimeInclude
{
    public function run()
    {
        $view = new InterpView();
        $template = <<<'PHP'
<h1><?php echo htmlspecialchars($this->title); ?> / <?= $this->secret ?></h1>
<?php if (count($items) > 2): ?>
  <p>many</p>
<?php elseif (count($items) > 0): ?>
  <p>some</p>
<?php else: ?>
  <p>none</p>
<?php endif; ?>
<ul>
<?php foreach ($items as $i => $item): ?>
  <li class="<?php echo $i % 2 ? 'odd' : 'even'; ?>"><?php echo $this->label($item['name']); ?>: <?php echo number_format($item['price'], 2); ?></li>
<?php endforeach; ?>
</ul>
<?php $total = array_sum(array_map(fn($item) => $item['price'], $items)); ?>
<?php $names = []; array_walk($items, function ($item) use (&$names) { $names[] = $item['name']; }); ?>
<p>Total: <?php echo $total; ?> (<?php echo implode(', ', $names); ?>) <?php echo $note ?? 'no note'; ?></p>
<?php for ($i = 0; $i < 3; $i++): ?><?= $i ?><?php endfor; ?>

<?php switch ($mode): ?>
<?php case 'a': ?>mode-a<?php break; ?>
<?php default: ?>mode-other<?php endswitch; ?>
PHP;
        $items = [['name' => 'disk', 'price' => 4.5], ['name' => 'cpu', 'price' => 10]];
        return [
            $view->render('one', $template, ['items' => $items, 'mode' => 'a']),
            $view->render('two', $template, ['items' => [], 'mode' => 'z', 'note' => 'n']),
        ];
    }
}

class InterpRuntimeReturn
{
    public function run()
    {
        $path = sys_get_temp_dir() . '/lararust_interp_' . getmypid() . '_ret.php';
        file_put_contents($path, '<?php
$seen = [];
foreach ($input as $key => &$value) { $value = $value * 2; $seen[] = $key; }
unset($value);
[$first, $second] = $input;
$label = "first={$first} second=$second";
$$dynamic = "dyn";
try { throw new \RuntimeException("bad"); } catch (\Exception $e) { $caught = get_class($e) . ":" . $e->getMessage(); } finally { $done = true; }
$matched = match (true) { $first > 5 => "big", default => "small" };
return compact("input", "seen", "label", "caught", "done", "matched") + ["dynamic" => $made ?? null];');
        $input = [3, 4];
        $dynamic = 'made';
        $result = include $path;
        unlink($path);
        return [$result, $input, $made ?? null, $label ?? null];
    }
}
