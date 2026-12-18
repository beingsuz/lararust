<?php if($a): ?>
  A1 <?php echo 1; ?> A2
<?php elseif($b): ?>
  B
<?php else: ?>
  C
<?php endif; ?>
Z <?php foreach($xs as $x): ?><li><?php echo $x; ?></li><?php endforeach; ?> W
<?php while($c): ?>w<?php endwhile; ?>
<?php for($i=0;$i<2;$i++): ?>f<?php endfor; ?>
<?php switch($s): ?>
<?php case 1: ?>one<?php break; ?>
<?php endswitch; ?>
